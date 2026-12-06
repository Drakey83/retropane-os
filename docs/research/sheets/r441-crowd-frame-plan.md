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

## The cuts checked against the records and the samples (2026-11-29, the owner: "didnt we already try this?", then "check the other six against the records, then build them all")

Checked before building; nothing was built, because five of the six do
not stand and the sixth is too small for a device run of its own.

| # | Cut | What the records and a closer read of the samples say | Stands? |
|---|---|---|---|
| 4 | The engine's mix at 22,050 Hz | **Tried twice and slower both times**: kit 50's run C about 8% slower (the OS mixer's 2x upsampling cost more than the engine saved), kit 99's runs 135-138 still about 1% slower (ref-rp.md; ROADMAP 7g1 names a 2-phase upsampler as the untried next step) | no |
| 1 | The water scan over a kept list | Assessed in ref-rp.md (R336's review): "each point-contents query reads every linked edict's `solid`, which the game writes directly, so no list of water brushes can be kept exactly". R430 already remembers the world's own point contents. And the size was misread: most of `RP_TraceContents` is the world's hull walk, not the scan; the scan is about 0.6 ms, not 1.5 | no (not exact) |
| 2 | The player's move worked once | Prediction on is the owner's ruling (kit 106, 2026-11-18, with the 20 Hz tick); the predicted move itself is 3 samples; the copies are `local_state_t`'s 64 weapon records, "not provably the same game" without them (ref-rp.md). The server's list of nearby entities a command cannot be kept between commands: the command's own touches run game code that changes it | no |
| 6 | Fight textures placed at the map's start | Misread: `Image_LoadTGA`, `RP_PicUpload`, `GL_UploadTexture`, the strings and the sort are **one frame**, the first of play (2,008 ms, the HUD's pictures placed), counted among the 958 slow frames. In the fight the ring rebuilt 17 to 54 textures a 2,000 frames at 0.5 ms each. Nothing a frame to cut | no |
| 7 | The tick's passes over kept lists | R435 already made `RP_StepFrame` read linked edicts only (2.1% to 0.9%). Folding it into the physics' own pass is not exact: a monster early in the pass could use a remembered step that a later entity's change should have dropped | no |
| 3 | The clock's pumps | Open, and a measurement first: ref-rp.md says the screen's pump already runs from the 1 kHz timer; which of the mixer's wake, the pad and the chip makes the 2.8 ms is not separated by the samples. Per-pump timers in the log are free and go into the next kit that has a real change | measurement only |
| 5 | The HUD's pictures | Open. R437's path is taken (no divisions); what is left is about a dozen float adds and multiplies a picture, a character of text being a picture. Part of it is the test's own log lines drawn on the screen in these runs, which a shipped game does not draw. About 0.3 ms | yes, small |

**So the plan above overstated what is to be had: about 0.3 ms stands,
not 6.5.** The lesson is CLAUDE.md's rule 2: each cut is checked against
ref-rp.md and the sheets before it is offered, not after.

What remains is the part "not designed yet": the models' lighting and
command walk (8.6 ms and a share of the helpers' 9.9 ms) and the
traces' float conversions. ref-rp.md (kit 104) records that iWMMXt did
not pay for the corners' multiplies; a fixed-point lighting pass has not
been tried. That is design work with its own sheet, not a list of cuts.

## The models' lighting in integers: read before designed (2026-11-29, the owner: "Yes, design it")

**It is built already.** ref-rp.md records it kit by kit: the vertices
and the light a normal in integers (`RP_StudioVertsFixed`,
`RP_StudioLightFixed`, kit 61), the normals lit only when a sent corner
reads them (`RP_StudioNCol`, `RP_LitNormal`, kit 72), the corners in one
pass (`RP_StudioCmdLit`, kits 53 and 68), the sort and fills (R360), and
its own summary: "ref_rp's own model path ... ~11% of the play, integers
already", "no hot spot". iWMMXt was tried on the corners (kit 104: not
where the frame waits) and the chip's own cull (kit 116: slower). There
is no integer lighting pass left to design; the sheet's line above
saying the lighting "still calls float helpers a vertex" was wrong.

**Where the float helpers' time is, measured** (run 440a's slow frames,
every caller counted: `RETROPANE_PROFILE_CALLERS_N`, new in
`xash-profile`): 10,469 samples (11.8 ms a frame) over about a hundred
callers; the largest is 1.0 ms.

| Callers | A frame | What it is |
|---|---|---|
| `RP_EmitPic`, `CL_DrawCharacter`, `RP_2DQuad`, `R_DrawStretchPic` | 1.3 ms, and about 0.5 ms of their own | 2D quads: 75 to 253 a frame in this run, where the HUD is about 40. The rest is **the run's own log lines drawn on the screen** (a character a quad) |
| `RP_HullCheckQ` | 1.0 ms | the integer hull check's float ends (the fraction where a trace stops) |
| `R_StudioSetupLighting`, `R_LightLambert`, `R_StudioLighting`, `R_StudioSetupChrome`, `R_EntityDynamicLight`, `R_StudioDrawPoints` | 1.5 ms | a model's light set-up, once a model and a bone (not a vertex): about 25 model parts a frame |
| `R_MarkLights`, `R_AddDynamicLights`, `R_PushDlightsForBmodel` | 0.5 ms, and 0.6 ms of `R_MarkLights`' own | dynamic lights marked down the world's tree each frame |
| `PM_PlayerTraceExt`, `SV_ClipMoveToEntity`, `PM_HullForBsp`, `World_MoveBounds`, `pfnWalkMove` | 1.0 ms | traces' set-up |
| about ninety others | 6.5 ms | each under 0.15 ms |

## What can be designed from this (not built)

| # | What | Vendor | Ours | About | Exact? |
|---|---|---|---|---|---|
| A | The run's log lines on the screen in a played kit | n/a (ours: a test's text) | the log goes to the card as ever and is not drawn in play; the frame-rate figure stays | 1.0 to 1.5 ms in a fight | the game's own picture unchanged |
| B | A model's light set-up | floats a bone | the light's direction turned into each bone's space in 2.14 integers, compared with the float way in a check mode as `rp_lit` does | 0.8 ms | only if the colour bytes come out the same; else the owner's ruling |
| C | The hull check's float ends | floats at each call's edge | the stop fraction kept in integers until the caller reads it | 0.6 ms | check mode, as R430's |
| D | Dynamic lights' marks | the tree walked a light a frame | a light that has not moved keeps its marks | 0.5 ms | exact (same marks) |
| E | The clock's pumps timed in the log | | a measurement | 0 | n/a |

**Together about 3 to 3.5 ms: 60 ms to about 57 ms.** Each needs its
records read first (B and C touch kits 51, 61 and 109).

## Where this leaves the goal

Measured, not assumed: the crowd's frame is about a hundred costs of
0.1 to 1 ms and a few of 1 to 3 ms, on a processor at its full clock
(624 MHz counted) with no float unit; the 2700G is not waited on. Two
days of exact cuts took the slow frame from 68 ms to 60 ms. No cut or
design found so far takes it to 33 ms in this fight with the look kept.
That is a finding, not a limit proven: what has not been looked at is
the game's own load in this room (16 to 24 monsters thinking and drawn
at once), which no cut here changes.

## The five pieces, each read before it was built (2026-11-29, the owner: "Yes, build them")

| # | Piece | What the code and the records say | Built? |
|---|---|---|---|
| A | The run's log lines off the screen in play | `Con_DrawNotify` draws the last lines of the log over the game, a quad a character. In free play (`-rpplay`) they are not drawn; the log goes to the card as ever; `-rpnotify` draws them | **yes** |
| E | The clock's pumps timed | each pump's time in the sound's minute line (`clock (the last 60 s): R441 ...`) | **yes** |
| D | A dynamic light keeps its marks | `R_MarkLights` is optimised already (kit 61: the foot once a plane; kit 66: the children asked for; R360: the face test in integers). A fight's lights are new or moving every frame (muzzle flashes, the slaves' beams, the flashlight with the view), so kept marks would seldom be used | no |
| B | A model's light set-up in integers | `R_StudioSetupLighting` is nine multiplies a bone turning the light into the bone's space, read afterwards by the integer lighting; `R_LightLambert` was cut in kit 114. What is left is making it only for bones a lit normal uses: about 0.2 ms, with every reader of the bones' light vectors to guard | no (small, not safe as a rider) |
| C | The hull check's float ends | the floats left in `RP_HullCheckQ` are the crossing's fraction and mid point (R358, kit 109): they are what makes the trace the same bit for bit as the engine's. In integers the game's moves would differ | no (not exact) |

**The emulator (the played kit, 75 s):** the game's 2D quads 60 a frame
with the log off the screen (run 440a on the X51v: 75 to 253). The new
line: 3,893 clock reads a minute; **the mixer's wake 680 ms, the pad 9
ms, the screen 13 ms, the card's turn 1 ms** (the emulator's times, the
PC's: the shares are what count). So `rp_time_us`'s 2.8 ms a frame is
the OS mixer waking inside the clock read, not the chip's or the pad's
polling: R437's pacing of the screen's pump had nothing to gain, which
is what run 438a and 440a showed.

**What this means:** sound is larger than the table at the top says:
the mixer's wakes in the clock read (2.8 ms), the write to it (1.4 ms)
and the engine's own mixing (1.1 ms) are about 5 ms of a 60 ms crowd
frame. The OS mixer runs on iWMMXt already (kit 99); what its wake costs
by part is in the log's `sound:` lines (run 440a: 315 cycles a sound
frame, 137 of them the speaker filter, limiter and dither). That chain
is the largest single piece found today, and it is ROADMAP 7g1's open
item.

Kit 441a: pieces A and E on kit 440a. Expected: about 1 ms of a fight's
frame from A. Not run on the X51v.

## Sound, read against the records before any design (2026-11-29, the owner: "Yes, sound next")

**The chain is done already.** R360 (r360-sound-chain-and-corners.md,
2026-11-23): the speaker filter, limiter and dither fused into one pass,
bit for bit the old samples over 40,000 test blocks, 176 to 135 cycles a
sound frame on the X51v (runs 341a-d); the paint buffer's clear and the
half-step resampler after it (steps 6 and 7); kit 99 put the mixer on
iWMMXt; 22,050 Hz mixing lost twice. Run 440a's own line: 315 cycles a
sound frame for the mixer's wakes whole, which at 44,100 frames a second
is **2.2% of the processor: about 1.3 ms of a 60 ms frame**, with the
engine's mixing about 1.1 ms more. "Sound is about 5 ms" above was
wrong: it took the samples' word for it.

**What the two measures disagree on, and that is the finding:**

- The mixer's cycle counter: 2.2% for all its wakes.
- The samples: 6.7% of the slow frames in the clock read and the sound
  calls (`rp_time_us` 4.1%, `rp_snd_write` 2.3%, `rp_snd_played` 0.3%).
- And the slow frames are short of samples: 958 frames of 60 ms are
  57,480 ms, and they hold 53,444 samples (one a millisecond). **About
  4,000 ms, 7%, were spent with interrupts masked for longer than a
  millisecond**, where the sampler's tick waits and a second one is lost.

So up to about 11% of a slow frame (6 to 7 ms) is inside calls that mask
interrupts, and the mixer accounts for about 2%. What else runs masked
inside the clock read: the pad. `drivers/tsc2046`: a stylus reading is
about 105 conversions clocked out by the processor waiting on each,
**about 2 ms**, and `ports/sys/src/input.rs` reads it at the game's
clock reads, at most every 4 ms, while the screen is touched. The
owner's controls fire by touch. The scripted fights never touch the
screen: the same room scripted ran 28.9 fps (run 347a) where the played
runs make 21 to 26.

Not proven: the emulator's pad answers at once (9 ms a minute), and run
440a has no line that times the pad. **Kit 441a's new line does exactly
that** (`clock (the last 60 s): ... the pad N ms`): one played run says
whether the pad is 0.2% or 10% of the fight.

**If it is the pad (a design, not built):** Windows Mobile's driver and
ours both clock every conversion with the processor waiting. The
settling is time, not work: the chip's drivers stay on between
conversions while its converter is left on, so a reading can be spread
over three clock reads (turn X on and return; later average 8
conversions of X and turn Y on; later Y, then the pressure): about 0.3
ms of the processor a reading in place of 2 ms, the same averaged values.
Whether the drivers do stay on between conversions is the chip's
datasheet to confirm and the X51v's to show (the settle curve the driver
already records), before any of it is built. It is also R355's subject
(the stylus look).

## Run 441a (the X51v, 2026-11-29, kit 441a played, 4 minutes, 5% volume)

Measurements, not decisions. Log: `local/half-life/run441a/card.log`
(card log port-runner-0510), samples beside it. Every card copy hashed
on the device before the run.

| | 441a | 440a |
|---|---|---|
| frames in the listed windows | 5,250 | 4,750 |
| average over those windows | 23.9 a second | 21.8 (21.6 as first counted) |
| frames over 50 ms | 1,163 | 1,491 |
| frames over 100 ms | 36 | 24 |
| slowest | 221 ms | 205 ms |
| slow frames (50 ms or more) | 961 of 61 ms | 958 of 60 ms |
| chip hangs | 40 | 1 |
| thinks put off, longest wait | 18,487, 14 ticks | 25,092, 11 |
| 2D quads a frame | 52 to 83 | 75 to 253 |

A played run is never the same fight twice, so 23.9 against 21.8 is not
this kit's gain by itself: the notify text gone (2D quads down by half
to two thirds) is the only change that could save time.

**The pad's timer** (`clock (the last 60 s): R441`), a minute each:

| minute | clock reads | the mixer's wake | the pad | the screen | the card's turn |
|---|---|---|---|---|---|
| 1 | 30,455 | 249 ms | 3,162 ms | 180 ms | 17 ms |
| 2 | 42,080 | 175 ms | 3,202 ms | 231 ms | 286 ms |
| 3 | 40,264 | 243 ms | 1,808 ms | 214 ms | 19 ms |
| 4 | 45,245 | 143 ms | 4,583 ms | 245 ms | 21 ms |

The pad's stylus read took 12,755 ms of the 240 s: 5.3% of the run (3.0%
to 7.6% a minute), about 3 ms of a 60 ms frame while the screen is
touched. The lead stands, at about half the size suspected: the pad is
the clock read's cost (the samples' 5.0% in `rp_time_us`), the mixer's
wake is 0.3%, the screen's pump 0.4%. The slow frames are still short of
samples (961 frames of 61 ms hold 52,706): the pad's masked 2 ms explain
part of that, the rest is not named by this run.

**The chip hangs** are back: 40 in this run (2, 8, 10 and 20 in four of
the report windows), 1 in run 440a, 16 in 435a. Nothing in kit 441a
touches the chip's words; not read further here.

## The spread stylus reading (built 2026-11-29, kit 441b; not yet run on the X51v)

The owner's yes after run 441a. What Dell's and Windows Mobile's drivers
do, and ours did: every settling conversion clocked with the processor
waiting (105 conversions, about 2 ms a reading). Ours now
(`rp_drv_tsc2046::Spread`, `Pad::pen_step`): one conversion turns a
channel's drivers on with the converter left on (PD = 01), the game goes
on, and a later clock read averages the channel's 8 conversions and turns
the next channel on. 28 conversions a reading, about 0.55 ms; the same
settling times as before (waited, not clocked) and the same average of 8,
so the same values. The buttons are read once an interval as before.

**It rests on one fact the X51v has not shown yet:** that the chip's
drivers stay on while nothing is clocked. So it checks itself:

- every reading: the first conversion after the wait more than 48 raw
  units from the average of the 8 means the channel had not settled (a
  fresh channel starts near 0 or 4095); that reading is made again the
  whole way at once, and after 8 such readings making up over a quarter of
  all, the spread way is off for the run (`pad: R441 ... is OFF`);
- the first 16 spread readings are each followed by a whole one, and the
  log says the furthest the two were apart (`pad: R441 the stylus reading
  spread over the clock reads: ...`);
- the run's end gives up a reading under way and powers the chip down;
- `-rppadfull`: the whole reading at once, run 441a's way.

What run 441b decides: the `pad:` lines (the fact), and the pad's column
of the `clock (the last 60 s): R441` lines beside run 441a's 1,808 to
4,583 ms a minute. Tests: 6 in the driver (the 28 conversions and their
order, the pen up, the comparison readings, the unsettled fall-back and
switch-off, the early end, a stylus lifted mid-reading), 1 in the port's
input (asked at every clock read until whole, the same events as a whole
reading).

