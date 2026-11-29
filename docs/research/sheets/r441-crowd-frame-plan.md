# R441: the crowd's frame after run 440a: where the 60 ms goes and the plan

The owner, 2026-11-29, after run 440a ("that looked better", 21.6 fps):
"Yes, plan it": the next cuts from that run's samples, the look kept, no
test until the plan is whole. The goal stands: 30 fps on average, no
frame under 20 fps. ADR-0039. No device run and no code for this sheet.

## Measured: run 440a's 958 slow frames (60 ms on average, 53,444 samples)

| Part | Share | A frame |
|---|---|---|
| The server: physics, traces, the packet to the client | 18.2% | 10.9 ms |
| Float and division helpers called from the engine | 16.4% | 9.9 ms |
| Drawing models | 14.3% | 8.6 ms |
| Drawing the world, lights, decals, sprites, HUD | 13.5% | 8.1 ms |
| The clock read with its pumps (OS mixer, pad, chip, card) | 4.7% | 2.8 ms |
| Copies and strings in the engine | 4.5% | 2.7 ms |
| The client's bones | 4.4% | 2.6 ms |
| Sound (the engine's mixer and the write to the OS) | 4.2% | 2.5 ms |
| The game's own code (monsters, player) | 3.6% | 2.2 ms |
| Textures placed or uploaded in play | 2.7% | 1.6 ms |
| The rest, in parts under 1.2 ms each | 13.5% | 8.1 ms |

Nothing is one large cost. The helpers' callers are spread the same way
(the hull check 16% of the adds, the HUD's pictures 10%, the player's
move 7%).

## The plan: cuts that change nothing drawn or heard

Each is read from the samples; "sure" means the code was read too.

| # | What the samples show | The vendor's way | Ours | About | How sure |
|---|---|---|---|---|---|
| 1 | The water and contents scan looks at about 2,000 entities a frame to find about 24 not-solid brushes (`RP_TraceContents`, `SV_WaterLinks`, `SV_TruePointContents`, `BoundsIntersect`: 1,800 samples) | every point asks the whole area tree | the map's few contents brushes kept in a list of their own, kept right as entities link and unlink; the same tests on 24, not 2,000 | 1.5 ms | the counts are the log's; the code is to be read |
| 2 | The player's move is worked twice a frame on one machine: the client's prediction and the server's own run of the same command (`PM_PlayerTraceExt`, `CL_PredictMovement`'s copies, `SV_CopyEdictToPhysEnt`, `SV_AddLinksToPmove`: about 2,400 samples for both) | a client predicts because its server is far away | the server's list of nearby entities built once a tick, not once a command; the client's prediction takes the server's result of the same frame where it is the same command | 1.3 ms | to be read |
| 3 | The clock's pumps: 28 reads a frame cost 2.8 ms (about 100 us each); R437's rarer chip poll did not show | n/a (ours) | each pump timed in the log (free), then the costly one paced by time, not by reads; the OS mixer's chain (137 of its 315 cycles a sound frame: filter, limiter, dither) read for work it repeats | 1.0 ms | the cause inside the read is not separated yet |
| 4 | The engine mixes at 44,100 Hz; of the game's 2,542 sounds 2,355 are 11,025 Hz, 185 are 22,050 Hz and 2 are 44,100 Hz (a headcrab alert and the Valve logo) | mix at the output's rate | mix at 22,050 Hz, the OS mixer upsamples (`-rpmix22`, built in R306): **the owner's ruling**, it changes those two sounds' top octave | 0.7 ms | sure of the counts |
| 5 | The HUD's pictures and text: 10% of the float adds still come from `RP_EmitPic` (R437's whole-picture path is not what the samples show) | texels copied | find why the fast path is not taken (a picture drawn in parts: the numbers), give those their own | 0.5 ms | to be read |
| 6 | Textures in fights: `GL_UploadTexture`, `RP_Upload`, `RP_PicUpload`, `Image_LoadTGA`, strings and a sort in play (R436) | upload when first drawn | the fight's pictures placed at the map's start as R433's walls are; the 8-bit ring sized for the crowd | 1.0 ms | partly sure (R436) |
| 7 | `RP_StepFrame` and `SV_Physics` themselves: a pass over every edict a tick (950 samples) | every slot every frame | the passes over the lists R433 and R435 already keep | 0.5 ms | sure |

Together about **6.5 ms: 60 ms to about 53 ms (19 fps) in the heaviest
crowd.** That does not reach the goal, and saying so now is the point of
this sheet.

## What the goal needs beyond these, and is not designed yet

The crowd's frame has to lose about 27 ms; the cuts above find 6.5. The
rest sits in three places, each a piece of design work of its own, none
ruled out and none proven:

- **Models (8.6 ms and a share of the helpers' 9.9 ms):** the vertices
  are fixed point already; the lighting and the command walk still call
  float helpers a vertex. A whole fixed-point pass over a model's
  lighting, or the PXA270's integer vector unit (iWMMXt) for the
  transform, is the candidate. Unsized.
- **The server's traces (the hull check and its helpers, about 5 ms):**
  the hull check is fixed point; its callers convert in and out of
  floats at each call. The monsters' trial walks could stay in fixed
  point end to end. Unsized.
- **The crowd itself:** 16 to 24 monsters each cost a think, a move, a
  set of bones and a model. Nothing above changes that count.

## What would overturn this

- Cut 1's list missing a brush the tree would find: a `-rp...check` mode
  that works both and counts differences, as R430's and R432's do.
- The pumps' timing (cut 3) showing the time is the OS mixer's own: then
  the cut is in the mixer, not the pacing.
- A played run after these showing the slow frame still at 60 ms: the
  shares above are of sampled time and one of them is misread.
