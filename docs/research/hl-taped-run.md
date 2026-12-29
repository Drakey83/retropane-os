# The Half-Life play-through as a taped, segmented run (K13, R816)

2026-12-22, and.

## Why the old way kept failing

`cargo xtask hl-bot` plays the whole game live with a route-following bot.
It is not repeatable:

- The engine seeds its random numbers from the wall clock.
- The frame time follows the PC's load.
- Any change to the bot changes how every map plays.

So each 6-hour run meets a new map where the bot loses its way (a
crouch-only vent, a train ride, a trigger back), and the run is lost. Five
whole runs, each ended by a different map. Nothing a run proved was kept
for the next.

## What others do (findings, not the answer)

Half-Life's speedrun and TAS community solved this problem.

- **Bunnymod XT and bxt-rs** ([BunnymodXT](https://www.github.com/YaLTeR/BunnymodXT),
  [bxt-rs](https://github.com/YaLTeR/bxt-rs),
  [features](https://github-wiki-see.page/m/YaLTeR/bxt-rs/wiki/Features)):
  - A run is a script of inputs, frame by frame (`.hltas` "framebulks").
  - It plays at a fixed frame time (`host_framerate`), so the game sees
    the same step whatever the PC's speed.
  - A segment starts from a save (`load tas-start`).
  - It records live play into a script (`bxt_tas_recording_start`).
  - They are open about its limits: "longer recordings, especially ones
    that depend on the RNG, will eventually desync". The fix they name:
    set `host_frametime` directly, because `host_framerate` loses precision
    in the double-to-float-to-double round trip.
  - They dump the RNG state for finding desyncs.
- **Full-game TASes are segmented**, one script per stretch, joined
  ([TASVideos, "segmented scripts 20:41"](https://tasvideos.org/Forum/Posts/372950)).
- **[goldfork](https://github.com/sansblues/goldfork)** builds exact save
  states because a Half-Life save and load is not exact.
- **Not ours to run:** BXT hooks Valve's GoldSrc engine. Ours is Xash3D,
  so the tool itself does not apply; its method does.

## Our engine, read (target/ports-src/xash3d-fwgs)

- **Random seed:** `COM_SetRandomSeed(0)` takes `time(NULL)`
  (`engine/common/common.c:109`), so every run draws different numbers.
- **Frame time:** `host_framerate` is applied only when no demo is being
  recorded or played (`engine/common/host.c:645`), and it is a float.
- **Shared seed:** each move's shared random seed (the weapons' spread)
  is the network sequence number (`sv_client.c:3476`), which counts
  every frame sent.
- **Where moves are made:** one place, `CL_CreateCmd`
  (`engine/client/cl_main.c:752`), after the client DLL's `CL_CreateMove`.
  A move can be read there, or replaced.

## The design: ours

1. **The tape** is one file a map (`<map>.rpt`): the moves (angles,
   movement, buttons, impulse, `msec`) as runs of identical frames, as in
   hltas's framebulks, plus the bot's own commands at their frames (a
   put-on's `rp_setpos`, a forced `changelevel`), so assists replay too.
   It is a few KB a map, read as it plays, never whole in RAM (ADR-0039).
2. **Exact steps:** while a tape records or plays, the engine's frame
   time is set directly to 1/32 s, a double, exact in binary, with no cvar
   round trip (bxt-rs's named fix, built in from the start). The random
   seed is set at the segment's first frame from the map's name. The
   network sequence the shared seed comes from is noted at that frame and
   checked on replay.
3. **Segments start from a load, not a transition:**
   - On entering a map, the run saves and at once loads that save.
   - The tape starts at the first frame after the load.
   - A whole-game replay does the same at every map, so a segment played
     alone and the same segment inside the whole game start from the
     identical load. That removes goldfork's problem (save and load not
     being exact) without building save states: both sides are always
     after a load.
4. **Sync marks:** every 32 frames the tape holds a short hash of the
   player's position and the random state (bxt-rs's RNG dump, made
   automatic). On replay a mismatch is caught at the exact frame, named
   in the log.
5. **A drift is repaired, not a failure:**
   - On the PC a drift is a bug to find (the marks say where).
   - On the X51v, whose processor may round its maths differently, a map
     that drifts is finished by the bot from where it is, and the run goes
     on. The log names the map and the frame.
   - Before the X51v: `cargo xtask hl-tape emu` replays c0a0's tape on
     the X51v's own kit in the emulator (the ARM's code, its software
     floats), so a rounding difference shows on the PC first.
   - On the X51v: `cargo xtask hl-campaign build` lays the tapes in the
     bench kit, and `cargo xtask hl-campaign taped` runs the whole game
     from c0a0 with them, the bot beside.
6. **Making the tapes:**
   - The bot plays each map once, recording.
   - The first recording that reaches the map's exit is that map's tape,
     and the bot is never needed for that map again.
   - A map whose tape fails is re-recorded alone, from its entry save, in
     minutes, never by a 6-hour run.
7. **Checking:**
   - `cargo xtask hl-tape check` plays every map's tape from its entry
     save, without drawing (`r_norefresh`), at full speed, a few at once
     at low priority.
   - It names each map: passed, drifted at frame N, or no tape.
   - The whole-game replay runs once at the end, as proof, and passes
     because every segment did.

## Why ours beats the original

- **Repeatable:** a map once passed stays passed. A bot change or another
  map's problem can never take it back.
- **Fast:** fixed 1/32 s steps with nothing drawn run far faster than real
  time on the PC. A failing map is redone alone, in minutes.
- **Exact steps:** the frame time is exact from the start, where BXT
  added it after desyncs.
- **No save states needed:** every segment starts after a load, in both
  the segment check and the whole run.
- **Drift is caught and repaired:** sync marks name the frame; on the X51v
  the bot finishes a drifted map instead of the run failing.
- **Assists replay:** they are taped like any input, so even an assisted
  map replays exactly. Assists can be removed later, map by map, without
  risk to the rest.

## What is measured before building on it

These are measured, not assumed. Each is one short run on one map.

1. **Do the same tape and the same load give the same play on the PC?**
   - The test: c1a0 recorded once, replayed twice, each 32-frame sync mark
     compared.
   - Pass: every mark equal.
   - If not, the first differing mark's frame names the cause.
2. **Is a save identical on the same frame of a replay?** The entry-save
   hash compared across two replays: the check that a whole replay's
   segments start where they were recorded.
3. **Does the shared seed (the network sequence) match after a load?**
   It is logged at the segment's first frame in both.

**Stop rule:** if test 1 fails three times after fixing what its first
differing mark names, the design is wrong. Stop and write down why before
anything else is built.

## Status

- 2026-12-22: designed. Nothing built yet. The bot fixes of the night
  (c1a1c's vent 18f021f1; c2a2f's trigger back c3c2091c) stay, because the
  bot is the tapes' recorder.
- 2026-12-22, 08:06: built and test 1 passed. `tape_rp.c` (record, check,
  play; driven by `cargo xtask hl-tape`), the engine's two hooks (the
  frame step in `Host_Frame`, the taped move in `CL_CreateCmd`) and a
  32 Hz shot clock. Recorded undrawn from c2a2e at about 4x real time:
  c2a2e 8,662 frames (87 KB), c2a2f 418, c2a2g 4,854, c2a3 5,721.
  Test 1 was run on c2a2e, the map in hand, instead of c1a0.
  - The first replay drifted at frame 96, the mark the first differing
    one named. Its cause was the tape's own word: `-rpplay` was also R425's
    hand-play start in `in_rp.c`, which at 2 s put the player at the
    fight's spot and gave god mode a second time (off). Renamed
    `-rptapeplay`, and the test
    `the_tapes_words_are_read_by_the_tape_alone` fails if any other
    platform file reads a tape word. That counts as one of the stop rule's
    three failures.
  - The second replay matched every mark: 8,662 frames, 270 of 270 sync
    marks (`local/runs/keep/k13-tape-check-0-exact.txt`).
- 2026-12-22, 08:16: the other kept tapes checked. c2a2f replayed
  exactly (418 frames, 13 marks); c2a2g and c2a3 drifted at their first
  mark, frame 32, yet c2a2g still left at its taped frame (4,854) for the
  taped map. Both maps are entered moving; c2a2e and c2a2f standing.
  Marks now carry the values they hash (place, velocity, health, server
  clock) and each segment logs its start, so a drift names the value.
  - Measured on c2a2g: the server clock was equal (1.1000 at the start,
    2.1006 at frame 32). The player was not: the recording began at
    (-1926.75 -3694.66 -444.34) moving (0 144.68 -138.09), the replay at
    (-1926.75 -3699.14 -440.06) at rest. The difference is exactly one
    1/32 s frame of that velocity. The two ways into a segment differ:
    the recording's save and load inside a running game moved the user
    one frame on; a replay's load from the command line stopped the
    user. (`local/runs/keep/k13-tape-check-2-cause.txt`.)
  - Fix: the tape (RPT3) holds the player's state at frame 0 (place,
    velocity, on-ground and ducking flags, and the server clock, which is
    compared, never set). A replay puts the user there and says when it
    had to. The world's own state needs no such help: its clock is equal.
    That is the second of the stop rule's three failures; each named its
    cause.
  - A tape cut off by its run's limit has no end record: it is no longer
    kept, and a replay whose tape runs out says so and stops. A stopped
    recording picks up with `hl-tape record from:N`, from the entry save
    it made there.
  - Proved, 08:21: c2a2g retaped with its start and replayed exactly,
    4,854 frames, 151 of 151 marks; the replay said it put the player
    (0.00 4.49 -4.28) on, at the taped velocity: the measured difference
    (`local/runs/keep/k13-tape-check-2-exact.txt`).
- 2026-12-22, 08:30: the whole game taping from c0a0 (27 maps in the
  first 6 minutes). Built for the X51v while it runs, as section 5 says:
  a replay given `-rpbot` as well hands a map to the bot at its first
  drift (a sync mark, a move on the wrong frame, a missing move, a tape
  for another map or one that ran out), and the next map's tape takes
  over at its own start; the result line names the map and the frame
  ("the bot finished it from frame N"). `-rptapedrift N` makes a drift at
  frame N, to prove the hand-over on the PC. A check carries the bot's
  routes for it. The tape's arithmetic matches the X51v's by
  construction (R620's PC engine is the same C, picolibc and options;
  no fast-math, no fused multiply-add on either, no `long double` in the
  game's code), so the X51v run is expected to need the bot rarely.
- 2026-12-22, 08:41: the first whole taping stopped itself at segment
  29 (c1a2) and showed two faults, each fixed at its cause
  (`local/runs/keep/k13-tape-whole-1-hang.log`):
  - c1a0e to c1a0c went back and forth ten times. The bot's assist at
    c1a0e's last point, the top of a lift the user never rode, put the
    user in mid air inside the level change; the user fell through it
    into c1a0c's way back, then c1a0e's, until the user fell clear. Fix
    (bot_rp.c): an assist at the route's last point, its level change,
    takes the change itself, as the bot's other forced changes do, and
    the user lands standing where the next map starts the user.
  - Those in-between maps never held the user long enough to save ("Can't
    savegame without a client!"), and ten segments began from nothing at
    (0, 0, 0). Fix (tape_rp.c): a segment's save is asked only with the
    user in the game, the old file is deleted first, and a segment begins
    only from its own save on the map it was made on; otherwise the save
    is made again where the user is now, and the log says so.
  - The engine then went quiet on c1a2, busy, 4 minutes without a line,
    after a state save. The same save, replayed alone, played past that
    point (98 s, point 51 of 96): it does not repeat. The recording's
    stall limit is now 3 minutes, so a repeat costs 3 minutes and resumes
    from its segment with `from:N`.
  - Retaping from c1a0e (`from:10`) with both fixes.
- 2026-12-22, 08:53: the c1a2 stop repeated on the retaping at the same
  moment, which made it provable. A sampler built for it (suspend the
  thread, read its instruction pointer, name it from the DLL's symbols)
  put the engine in `R_CreateDecalList` under `SaveGameState`, walking a
  surface's decal chain that never ended. The engine's own memory, read
  out while it spun, showed three decals pointing to themselves and
  chains crossing from one surface to another.
  - Cause: `Mod_LoadWorld` keeps the world when the same map loads again
    ("already loaded?"), so its surfaces kept their decal chains, while
    `R_NewMap` wiped the decal pool under them. The next decals were
    appended to chains of reused pool entries and looped. Every segment
    start (a save, then a load of the map the user is on) does that, and
    so does a player loading a quick save on the map the user is on.
  - Fix (the engine patch, ref_soft's `R_NewMap`): the world's surfaces
    let go of their decals before the pool is wiped.
  - Also: a stuck recording now keeps its finished tapes and entry saves
    before the watcher ends it (it lost them before), and `from:N` takes
    only its own entry save, so an older recording's saves, numbered
    another way, are never mixed in.
  - Retaping from c1a2 (`from:19`).
  - Proved, 08:57: from c1a2's entry save the same autosave after the
    headcrab fight finished ("Saving game to save/autosave.sav") and play
    went on.
- 2026-12-22, 09:09: taping since the decal fix, without a stop: c1a2
  (segment 19, 7314 frames), c1a2a (2115), c1a2b (2702), the c1a2c side
  trip (452) and back through c1a2b (2681), now c1a3. The new level-change
  assist took c1a2b's last point straight into c1a3. One put-on landed in
  a wall on c1a2b and the bot stepped back a point by itself, as built.
- 2026-12-22, 09:23: segments 19 to 53 taped (c1a2 to c2a2f, On A Rail
  nearly through), then c2a2g looped: point 50 assisted eleven times.
  The user stood right over it (3 units across) but 50 units above the
  route's point, on a floor a lift parked up; each put-on raised the
  user clear onto it, 10 units outside the reach test's height. The
  three-in-a-row rule had two ways out (a clear point within five ahead,
  or the level change near the end) and neither held there, so it did
  nothing.
  - Fix (bot_rp.c): the third way out: the point counts as reached and the
    user walks for the next (its leg's use made as a reached point makes
    it).
  - The run held the engine in xtask's own process, so its tapes were
    kept by hand as `keep` keeps them (000 to 053 and segment 54's entry
    save); resumed `from:54` with the progress limit at 10 minutes, so a
    loop like it ends in 10 minutes with the store kept, not 30.
- 2026-12-22, 09:45: segments 54 to 71 taped (c2a2g, the c2a2g fix
  proved, through c2a3, c2a4 and its c2a4f side trip, to c2a5 and c2a5w:
  Questionable Ethics and the start of Surface Tension), then c2a5w and
  c2a5x went round: c2a5w was played three times (segments 71, 73, 75)
  and the loop guard skipped c2a5x with a forced level change to c2a5a
  (segment 76, one frame). A skipped map isn't the whole game, so
  segments 72 on are not kept.
  - Cause (the route generator): c2a5w and c2a5x are joined twice
    (landmarks `wtoxa` and `wtoxb`, 1,500 units apart). c2a5w's route
    leaves by `wtoxb`, as the speedrun does, but c2a5x's route was worked
    from the first trigger in c2a5w's list that leads there, `wtoxa`. The
    user came in 1,400 units from its first point; the put-on there stood
    the user in the `wtoxa` trigger back to c2a5w, whose one route sent
    the user round again.
  - Fix, both ends of the class (any two maps joined more than once):
    `hl-route` enters each visit through the level change the visit
    before it really leaves by (the trigger its last point stands at),
    and the bot, among the visits for the same way in, takes the one
    starting nearest where the user stands.
  - Tapes 000 to 071 and entry saves to 072 kept by hand; the routes made
    again, then `from:72`.
- 2026-12-22, 10:40: segments 72 to 88 taped (c2a5x played across
  properly with the c2a5w fix, then the rest of Surface Tension, Forget
  About Freeman and the Lambda Core to c3a2d). Two faults, each fixed as
  a class, and segments 85 on taped again:
  - c4a1 (Xen) skipped. The map's arrival teleports the player from the
    landmark at (0 2496) to "tele" at (96 1936) as it loads, before the
    bot's first look; the route's first two points are the speedrunner's
    at the landmark, so the bot walked back for them over the void, fell
    into `deathfall` (a player_loadsaved) three times, and the loop guard
    forced c4a2 after 15 s. Fix in the bot (`Bot_Rejoin`): on entry the
    route starts at the nearest of its first 8 points within 160 units of
    the user, and mid-map, a move further in one look than 2,000 units a
    second allows, with no load and no put-on of the bot's own, rejoins
    the route at the nearest point ahead. Any map's teleport works with
    no per-map script.
  - c3a2a cut 5 points from its end: the 15-minute map limit ran out
    while the user was still making ground (points 348 to 365 in the
    last minute, fighting alien grunts on a 370-point route). The
    limit now counts from the last route point reached: 5 minutes with
    no new point, or 45 minutes on one map in all.
  - Tapes 000 to 088 and entry saves to 089 kept by hand (the c4a1 tape
    and on discarded), then `from:85` so c3a2a is played whole.
  - `from:85`: c3a2a played whole (31,126 frames, all 370 points, out by
    its own level change). On c4a1 the rejoin worked (point 4, 40 units
    from the user), but the next point is the speedrun's: 1,500 units
    down onto an island 1,840 across, crossed at strafed speed. Walked
    off, the user fell short into `deathfall` and the map was skipped
    again. Fix in the bot: before a drop or a jump down, the gap is
    checked against the engine's physics (a jump's 268 up, gravity 800,
    320 across: about 770 units for that fall); a landing beyond it is
    put on, an assist. Tapes 085 to 088 and saves to 089 kept, then
    `from:89`.
  - `from:89`: the long drop was put on as designed ("1,840 across and
    1,496 down: a run off the edge reaches 767"), then the user fell
    between two islands (262 across, 37 down) and reloaded three times
    again. The route tags that leg "walk", and its "jump" sits on the
    speedrunner's takeoff (`hl-demo-routes` marks the takeoff, `hl-route`
    the landing; the bot jumps 120 units before either), so the user went
    over the edge in the air. Two more general parts in the bot:
    - an edge check: on the ground, the player's hull traced down from 20
      units ahead to 72 below the point's height; no floor and no water
      is a gap, jumped when the engine's jump reaches the point, else put
      on;
    - a fall net: in the air, falling, more than 200 units under both the
      point left and the point walked for: put on the point (c4a1's
      `deathfall` sheet lies at z -704, its islands near 150).
  - With the three, c4a1 was crossed for the first time (the net caught
    the user three times between islands, the edge check jumped one gap),
    to the route's end in 98 s. There the route grew: c4a1's level change
    is use-only (spawnflags 2, fired by the map's own script), so standing
    in its middle does nothing, and the bot appended the middle again each
    time it was reached, 609 points in 30 s, each counted as progress (so
    no limit started). Fix: the middle is appended once; reached again,
    the level-change assist takes the change, sent once.
- 2026-12-22, 11:02: **the whole game taped on the PC**, c0a0 to c5a1, in
  100 segments (000 to 099; `from:89` taped the last eleven in 7.5 minutes of real time, engine build included,
  29,821 frames). c4a1 played to its end with the three Xen fixes and left
  by the level-change assist at once ("point 70 is the level change").
  c4a2 to c4a1f were crossed with no stop: the fall net and the gap check
  caught every Xen fall; c4a1b's 5,977 frames are mostly put-ons undone by
  its arrival teleport (R972). c4a3 has no route: the Nihilanth's arena
  needs the boss killed (the multi_manager `tele_exit_mm` fires
  `change_to_c5a1`), so the bot's no-route assist changed level after
  11 s. The tapes therefore cross the final boss, as they do the Gonarch,
  by assist; a boss leg in the route format is R972's. Next: every tape
  checked alone (`hl-tape check`), then the whole replay.
- 2026-12-22, 11:20: three findings, and a retape of the whole game for them.
  - **The checker loaded each segment twice.** A segment checked alone
    starts from the save the command line loads, but the recorder's new
    guard (a segment begins only from a save asked for on that map) saw
    no map asked and made the save again, 0.1 s of server time later, so
    every segment drifted at its first mark. Fixed (`tape_rp.c`): a save
    the tape didn't ask for is taken as loaded. Checked again, segments
    0 to 6 and 8 to 12 replayed exactly; 7 (c1a0d) drifted at frame 1,408,
    still leaving at its taped frame, and 13 (c1a1a) at frame 32, 19 units
    short a second in: the start state a check makes differs from the
    recording's there in something the begin record doesn't hold (open).
  - **PC tapes drift on the X51v by last-place rounding.** c0a0's tape,
    replayed by the X51v's kit in the emulator, matched to frame 576 and
    drifted at 608: x 1 ulp apart, the tram's velocity 2 and 4 ulps, the
    level left at the same frame (the drift line now names each value
    that differs, to the bit). Cause, by elimination: not picolibc's
    float algorithms (`__OBSOLETE_MATH` the same on both), not its
    machine folders (exactly rounded functions only), not the compiler
    (no FMA, no fast-math, the same `-O2` and float literals), not the
    fused dot (`rp_fdot.h`, proven bit-exact); the X51v's game modules
    take our own integer `sin` and `cos` (`hal/mem/src/trig.rs`, R294),
    the PC build picolibc's. Fix: the same `trig.rs` built for the PC
    (`ports/xash/pc/trig.rs`, a static library each game DLL links before
    picolibc). The tapes made before it are kept in
    `target/hl-tape/store-old-picolibc-trig`.
  - **The two bosses fought, not skipped** (`Bot_Boss`, R972): on a map
    whose route reaches no exit, a live Nihilanth or Gonarch is fought.
    From the game's source: the Gonarch is hurt only in hit group 1; the
    Nihilanth's health stops at 1 until its crystals are broken (each
    breakable's relay kills a recharger `n_rechargerN`) and a hit in group
    2 opens the way to the killing shot. The bot shoots the crystal still
    feeding it, then the boss at the middle of that hit box as the engine's
    bullet trace builds it (`Mod_HullForStudio`), with the python, letting
    go each quarter second so the gun reloads; out of sight 2 s, the user
    is put on the nearest world floor that sees the target (300 to 1,500
    units, an assist); on its death the map's own ending plays for 30 s
    before any assist.
  - **Proved, 11:28:** c0a0 taped on the PC with the X51v's `sin` and
    `cos`, replayed by the X51v's kit in the emulator: exact, all 1,232
    frames and 38 marks (`local/runs/keep/k13-tape-emu-3-trig-exact.log`;
    before the fix it drifted at frame 608).
  - **The load-frame drift (segments 7 and 13), found:** from a segment's
    save asked to its first taped frame, the client's moves went to the
    server untaped. Recording, those were the bot's held keys (+forward
    and the like, which the tape never holds as commands: the moves carry
    them); replaying, nobody's. So the same save left the player in a
    different state each way, and the begin record put back only where the
    user was and how fast, not the ground, duck and step state the moves
    had changed. Fix (`RP_TapeMove`): an empty move through those frames,
    recording and replay alike, so what a load leaves is the save's alone.
    The whole game is taped again with both fixes.
  - **The clock-timed monster searches (segments 19, 24, 25, 26 of the
    first retape), found and fixed:** the drift began in the monsters, not
    the player (c1a3a's first grunt took 286 trial walks to start its task
    recorded, 357 replayed). R432's two windows for route searches, a
    frame's and a think's, read the wall clock, so a busier moment stopped
    a search at another step and the monster chose otherwise. Now any run
    that must repeat gives `-rpsearchwork 60` (`hltape::REPEAT`, beside
    `-rpnoload`): both windows count trial steps, the frame's still one
    shared by every monster. The X51v's replay gets the same words, so its
    monsters choose as the PC's did; and a frame's cost is bounded by its
    work on any machine. The count is a first value from the X51v's
    measured step costs (R975 reads it on the device). Retaped again with
    it.
- 2026-12-22, 12:57: **the third retape taped the whole game again**, c0a0
  to c5a1 in 100 segments ("the game's end reached: c5a1, the campaign's
  last map, after 101 maps and 602 assists"; runner's log kept,
  `local/runs/keep/k13-retape3-whole-game.log`), with the trig, load and
  work-window fixes. Checked as it went: 0 to 18, 20 to 23, 25, 27 to 45,
  47, 48, 50 to 53 exact; 19, 24, 26, 46, 49, 54 to 56 drifted.
  - **Two more causes found in those drifts, both fixed:** (1) the
    weapons' spread seed was the netchan's sequence number, untaped and
    counted by the wall clock through a load's reconnect (two checks of
    c1a3 matched each other exactly and both parted from the recording;
    every drifting segment had the bot fighting first, 8 to 18 times):
    now from the segment and frame while taped or played (8ecba3a9);
    (2) the bot's low put-on wrote the duck on the player itself, untaped:
    now `rp_setpos`'s sixth word (44c7453a). c2a1's early drift (frame
    96, no fight yet) is still to be traced if it stays.
  - **The Nihilanth:** two of its three crystals broken; the third's box
    centre lies inside the rock it is set in, so no trace ever reached it
    and every place was "out of sight" for 14 minutes, then the
    no-route assist ended the map. Fixed, and c4a3 taped alone
    (`record from:99`) until it ended (log kept,
    `local/runs/keep/k13-nihilanth-beaten.log`): all three crystals
    broken in 30 s, the boss dead after 90 s of fighting, the map's own
    ending on to c5a1, 3,883 frames and 4 assists. Four steps, each from
    the last test's log:
    1. A target is in sight when the world's trace reaches it or ends
       inside its box (`Bot_Sees`): a bullet stops at the crystal first.
    2. Still "no floor in sight": the floor search dropped only 400 units
       and the shot reach was my own 1,600, but the arena floor is ~4,000
       below the high crystal. The reach is now 6,000 (the python is
       hit-scan to 8,192), and floors come from a grid of columns 128
       units apart, 2,000 across, each traced down through up to six
       floors to 4,500 below the target; the nearest floor with the shot
       wins.
    3. The boss then fell from 833 to 1 health in 40 s and stayed at 1
       for 120 s: the game keeps the Nihilanth at 1 until a shot lands in
       hit group 2 (the brain, in its opened head), and the shots aimed at
       that box's middle hit the head around it.
    4. At that floor, a shot is fired, and a floor chosen, only where the
       engine's own bullet trace (`SV_Move`, the studio hit boxes, as the
       python's shot is traced) puts it into group 2 (`Bot_HitsGroup`).
       A log line every 10 s of the fight gives its health, place and the
       aim, so a run's log shows whether the shots tell.
    The other way, the textbook way: a speedrun's route or a scripted
    aim at fixed points from a human's run. Ours is found from the map's
    own geometry and the engine's own traces, so it holds for any
    crystal or boss the bot meets and needs no recorded route.
- 2026-12-22, 13:35: **the fourth retape (every fix to then) and a fifth
  cause found.** Retape 4's checks as it went: 0 to 18 and 20 to 23
  exact, then 19 (c1a2, frame 1472) and 24 (c1a3, frame 640) drifted, as
  in retape 3. Found, not guessed, with two new tools:
  - `RP_TAPE_HOME` (a run's own home under `target/`) and
    `RP_XASHPC_DIR` (a PC engine built in its own folder) let one segment
    be retaped and checked, traced, beside a whole recording without
    wiping its folder or writing over the engine DLL it has loaded.
  - `-rptapetrace` now names what the player stands on, when not the
    world, and hashes the whole world at each traced frame (every live
    entity's place, motion, think time, solidity, health;
    `rp-tape-world`); `-rptapedump N` lists each entity's hash from frame
    N, so two runs' logs name the first frame and the entity that parts.
  - c1a2 retaped alone drifted too (frame 1504). The player trace parted
    at frame 1473: the recording stood on entity 320, 2 units up, the
    replay on the floor. 320 was freed that frame, its last box 4 by 4
    by 4 on the floor, moving by steps: a cockroach (its box (-1,-1,0) to
    (1,1,2), padded 1), squashed by the recording's player; the replay's
    had wandered elsewhere. The world hash then parted at **frame 1**, in
    one entity: an `env_spark`'s think time, a random draw.
  - **The cause:** the numbers were reseeded every frame from the
    segment's first frame, but not while its save loads. The engine
    spawns or restores the world and runs its settle frames there, and
    anything that thinks then (a spark, a cockroach) drew from whatever
    the process had drawn before: a fresh check's state, or the last
    map's in a whole run. **Fixed:** `SV_SpawnServer` reseeds from the
    segment's number once the engine's own salts are drawn
    (`RP_TapeSpawn`), and every frame while the save loads reseeds from
    the segment and the server's time, which a recording and its replay
    share there (`T_LoadSeed`).
  - That alone did not make c1a2 exact (now frame 1536), nor c1a3
    (672). Traced again: c1a2's world now equal for 48 frames, then two
    `env_beam`s' think times parted at frame 49 (the frame after the bot
    used its leg's end); c1a3's world parted at frame 1 in a `speaker`'s,
    each a random draw with the rest of the world equal. **The second
    cause:** the reseed ran at the host frame's start, and the client
    ran before the server in that frame (the bot, the console's
    commands, the client's update and its move; after a load its whole
    reconnect), so whatever it drew went into the world, and a
    recording's client and a fresh replay's do not draw alike.
    **Fixed:** `Host_ServerFrame` reseeds before the moves are read
    (`RP_TapeServer`): from the segment and frame while one runs, from
    the segment and server time while its save loads. The server's
    numbers now come from the server's own count.
  - Result: c1a2 **replayed exactly** (6,872 frames, 214 marks), the
    segment that drifted in every retape. c1a3 still parted at frame 1
    in a `speaker`'s think. A count of the draws between reseeds
    (`rp-tape-seed` lines, the engine's `rp_rand_draws`) showed the
    recording's reload drawing 39 after the world's spawn and the cold
    check 6,071. **The third cause:** every restored entity is
    precached, the world first, and the world's `SENTENCEG_Init` deals
    every sentence group's order (thousands of draws) once per process:
    a cold check dealt it, a recording's reload in a running game did
    not, so the speaker's own draw came from another place in the
    stream. Beside it, a few statics the game keeps outside the save
    for the whole process (`g_talkWaitTime`, the grunts' question, the
    squeak's and tentacle's sounds, and function statics in the apache,
    hassassin, ichthyosaur and the tracer counts). **Fixed:** in a taped
    run `SENTENCEG_Init` deals again on every load, where a cold start
    deals, and `RestoreGlobalState` (a load's first call into the game)
    gives the rest a fresh process's values: a segment begins from its
    save alone, in a running game or a fresh one. Proven on c1a3 by the
    path a whole taping takes (saved and loaded in the running game,
    checked in a fresh one): world hashes equal for all 199 traced
    frames (before: parted at frame 1), and the replay held every sync
    mark to the tape's end at frame 1,145 (before: drifted at 768).
  - `record only:N` tapes one segment alone from its entry save and
    stops at its map's end, for a retape of one map.
  - Two candidates ruled out by reading: the server's tick rule under a
    slow PC (`RP_Load`, the wall clock) and the monsters' think budget
    (the clock unless `-rpsearchwork`): every taping, check and replay
    already passes both (`REPEAT`: `-rpnoload -rpsearchwork 60`).
  - The other way: TAS tools for Half-Life fix the shared random seed
    at a run's start and replay from the first frame, so they never meet
    a mid-run load or a client that differs between taping and playing;
    a segmented run must make each load a start of its own and keep the
    client's draws out of the world, and this does both, from the
    segment's own numbers.
- 2026-12-22, 19:00: **retape 5, the whole game, every segment exact.**
  Taped from c0a0 on the engine with the three fixes above (home
  `target/hl-tape-r5`, engine `xash-pc-r21`), each segment checked alone
  as it finished: 0 to 98 replayed exactly, c1a2, c1a3 and c1a3a
  included (the drifts of every earlier retape). Then the whole game's
  replay in one process from c0a0 (`hl-tape play`): 0 to 98 exact
  (about 390,000 frames), 99 drifted at its first mark.
  - c4a3 first stalled: the Nihilanth at 1 health rose to 2,100 units
    over the user and stayed. It holds itself at the height plus up to
    1,000 (more each think it can't see the user), under its map's
    ceiling, and its head (group 2) opens on top; the bot's vantage
    search began 1,000 over the target and never met the arena's high
    floors. Now from 3,000 over, 2,600 across, twelve floors a column:
    the boss died 91 s into the fight (a put-on to a floor at z 2,296).
  - Segment 99 was taped on from its save (`record from:99`), which saved
    and loaded it again before taping and began a server tick on (1.1501);
    the replay reached c4a3 by its level change and began at 1.1000. Now
    a run from segment N starts from N's save as loaded, as a lone check
    did. Retaped so (3,878 frames, the boss dead in 91 s, on to c5a1) and
    `hl-tape play 98`: c4a1f into c4a3 replayed exactly (434 frames, 13
    marks; 3,878 frames, 121 marks).
- 2026-12-22, 22:40: **the first taped runs on the X51v** (the bench kit,
  retape 5's 100 tapes, the ready at 21:30).
  - Run 1 (switcher 9a3079d4) faulted 6 s in, twice (with and without
    `-rpnoholdend`): a `strd` to the stack in the 1 ms pump, the IRQ's
    own mode (spsr 0x93). `rp_irq_entry` called its handler on the
    interrupted sp, which may be 4 mod 8 between two pushes; R999's u64
    division and the mixer's tick then stored misaligned. Fixed in the
    entry (R1002, 9865f576: sp rounded down to 8 for the call).
  - Run 2 played segments 0 to 9, 8 exactly. Three faults, each a finding:
    - "the move of frame 3 came at frame 6" on c0a0c and c1a0d: `-rpdemo`
      starts a demo each time the client comes back, and a segment's
      in-game load brings it back, so each segment spooled a demo header
      (~40 s on the card) while the server ran frames with no moves. The
      PC replay records no demo; the taped run now doesn't either.
    - c1a0e left for c1a0a on frame 1 (a move missing the same way), the
      bot went back a map, and every later tape was for another map than
      the game's. Now a tape for another map hands over to the tape of
      the map the game is on, the nearest number within 16 whose start
      is within 64 units of the player (`T_Resync`).
    - Out of memory on c1a1f, 17 maps in (`_Mem_Alloc` of 45 KiB, 36,676
      KiB in use): the heap's lines say only its high water. Each played
      segment's start now lists the engine's pools with their change, so
      a pool that grows at every load shows itself.
  - Run 3 (no demo, the resync, the pools listed): c0a0 and c0a0a exact,
    then c0a0b "left at frame 1 for c1a1". The bot's clock watch (R791:
    20 s of real time with the game's clock still, then the last autosave
    loaded at 40 s) counted a taped map's two loads, the level change's
    and the segment's own, over 40 s on the X51v, and loaded the card's
    autosave, an earlier run's c1a1. Now the watch stands down while the
    tape owns the game (`RP_TapeOwns`: every segment's save, load and
    reconnect, and a played segment the bot hasn't taken).
  - The pools on the X51v: 20 to 26 MiB live at each segment's start,
    with no pool growing at every load (the PC's 46 segments the same),
    but 35.3 MiB of heap in use when c1a2a's 1.66 MiB block was refused:
    2 MiB free in 722 holes of the C heap, 3.5 MiB in the large blocks'
    holes, none whole. Fragmentation over many maps, not a leak; Game
    Mode's smaller heap meets it sooner (a reminder row for the long
    play). For the taped run: `hl-campaign taped` loads the runner
    again, fresh, from the last segment begun (`+load rpt-NNN -rpfrom
    N`, the X51v's own save at its start) when a leg ends short of the
    game's end, as every segment was proven cold on the PC; a segment
    that ends two legs stops the run.

### Run 10 (2026-12-23): the first unbroken run, and the leak found

One run from c0a0 with no reloads (card log 0019), on the engine with the
surface trim and the sound purge. Segments 0-11 replayed exactly, c1a1 to
c1a1f were finished by the bot; at the change into c1a1b (26 minutes in)
the map's 2.97 MiB file was refused with 5.2 MiB free in the large-block
region: its largest hole was 2.3 MiB, the rest cut up by long-lived 64-128
KiB texture blocks and models.

The texture list at each segment's start (new in this kit) named the
cause: the renderer's textures climbed from 815 (segment 8) to 1,059
(segment 14), 652 of them model skins, the apache's, loader's, forklift's
and G-Man's among them, though their maps were long gone. Only the current
map's world textures were held: world textures were freed, model skins
never. ref_soft's `Mod_UnloadTextures` has the studio case commented out
(`// Mod_StudioUnloadTextures( mod->cache.data );`), where ref_gl calls it:
every model a map change freed left its skins behind for the whole game.
A leak a player would hit, not a test artifact.

Fixes (R1003): the call restored, as ref_gl has it; and a refused
allocation now also frees, at once, the models the last map used that the
new map hasn't asked for (the engine frees exactly those once the map is
in: `Mod_FreeUnused`), so the old map's models and the new map's file never
have to fit at the same time, GoldSrc's flushable cache brought back.

### Run 11 and the PC replay (2026-12-23): the skins fix held, a game bug found

Run 11 on the X51v (card log 0020) went past c1a1b's change with the skins
fix, 47 minutes into c1a2: the leak was gone (88 models freed early at map
changes, the sound purges 2.33 and 3.98 MiB). The tape replayed exactly
through segment 11 and drifted on every map from c1a1 on, the bot finishing
each one with rescues: 45 in 8 maps, the wall-walking watched and stopped
the run for.

The PC replay of the same tape from c0a0 then stopped in c1a4k (segment 31)
on a trashed heap header, the same block every run. To find the writer:
the PC game host now gives the game's heap a fixed address (Windows'
randomization had moved it each run), so the trashed header's address
could be watched in the next run; a tripwire walked down the frame
(host stages, server stages, client messages, the player command's
steps) named `pfnPlayerPreThink` in c1a3, three minutes before the check.
There `CBasePlayer::PreThink` cast the train Gordon steps off to a
`CFuncVehicle` and cleared its `m_pDriver`: a plain `func_tracktrain` has
no such field, so 8 bytes past the train's object (4 on the X51v) were
zeroed, the next block's header. The SDK's other two driver writes check
`Classify() == CLASS_VEHICLE`; these two didn't. Fixed at the source
(hlsdk-portable.patch, 4ed0cbba); the replay from c0a0 passes c1a4k with
the watch armed and nothing trips.

### The tapes themselves were not a playthrough (2026-12-23)

The third retape's own log ends "after 101 maps and 602 assists": the
recording bot was put on 602 times in 87 of the 101 maps (114 nudges
under 64 units, 317 of 64-255, 133 of 256 and more). A replay that never
drifts still replays those put-ons. Worst first:

- The intro's tram (c0a0b-c0a0d): a ride was progress only for 45 s while
  it took the user no closer to the route's next point; the tram's loops
  took unattended, so the user was put off it 25 times, the first
  7,581 units ahead; c0a0e, with no route, forced its level change at 10
  s and skipped the ride's end. Fixed in bot_rp.c: a ride that moves is
  waited out (240 s, longer than any in the game), and a map with no
  route waits while the user rides.
- The rest: 63 of 104 visits follow the speedrun's path as waypoints
  (R782), the others the generated routes; both still needed put-ons. The
  speedrun's demos hold every frame's buttons, aim and place, not only the
  path, so the next step is to follow the runner's own moves where the
  waypoints lose them (the jumps, duck-jumps and uses at their places).

The pass rule for a tape from now on: zero put-ons and zero forced level
changes in its recording, and a replay with zero drifts, before any
X51v run.

### The bot made a player, and the tapes moved to the emulator (2026-12-23 afternoon)

The old recording's 602 put-ons, by what came before each: 445 no progress
for 10 s, 84 falling off the route, 32 forced level changes (about 30 of
them "point N is the level change": the user stood at the exit and the
level didn't change), 17 gaps no jump reached, 11 ways into a level change
back, 10 drops too far, 3 rides.

Done, each in bot_rp.c or hlroute.rs:

- Rides: a moving ride is waited out (240 s), a no-control train
  (spawnflag 2, the intro's tram) is a ride stopped or not, the user
  stands on a ride whose next point is far, and a map entered on a ride is
  routed from where the ride ends (its path_track chain's last point). The
  intro's first five maps now play with no put-on (25 before).
- Blocked: after 1 s without progress the user jumps what is low and clear
  above, or side-steps the clearer 45-degree way, alternating.
- The long jump, once the user has it: reach worked out at 560 across
  and 299 up, made crouch-then-jump as pm_shared fires it.
- Each forced change at a reached exit logs the nearest
  trigger_changelevel: live or off, and whether the user is
  inside it.

Tools:

- `cargo xtask hl-tape emu-record [first-map|from:N] [secs]`: the taped
  recording on the emulated X51v (the ARM build, soft floats), its tapes and
  entry saves copied off the card into the store, any assist fails it.
  About real time (c0a0's 38.5 s of play in 37 s). Its first tapes replay
  exactly on the emulator (`hl-tape emu`, now with every stored tape).
- `cargo xtask hl-bot-map [log]`: each visited map from above with the
  walk (a "walk" line each second), start, end and put-ons, in
  local/runs/bot-map.

Next, in order: the whole-campaign PC bot run with these, its put-ons map
by map fixed until a run has none; then `hl-tape emu-record` of the whole
game (zero put-ons, its replay exact); then the X51v replays it and the
frame rate is measured while playing only.

### What the walk pictures and the emulator's first 18 maps found (2026-12-23, late afternoon)

The emulator recording through c1a1d: 50 put-ons (36 no progress, 9 falls,
4 forced level changes, 1 gap). Each worst map was read from its walk
picture and its lines, and each cause fixed at its root:

| Map | What the user did | The cause | The fix |
|---|---|---|---|
| c1a0e | climbed the same ladder up, down, up | the speedrunner's own hesitations copied into the taught route | movement-only loops back to a place cut from taught routes (318 points of doubling back across the game) |
| c1a0e | walked off the lift's top into the pit | a lift point had no behaviour of its own | at a lift point the user waits until it has carried the user and stopped, use pressed while it's still |
| c1a1c | refused a 2,264-unit "drop" | the runner slid down sloped walls; the route kept only the ends | a fall cut mid-air by slope touches is a "slide", followed without the free-fall check (15 in 12 maps) |
| c1a1d | hung 30 units under three ladder tops | aimed from the eyes, looking down at the top, which on a ladder climbs down | climbs and swims aimed from the feet |
| c1a1, c1a0b, c1a0d | stuck under vents and ledges, put on ducked | taught jumps were written at the takeoff; the bot jumps on its approach to a jump point, so it jumped 120 units early and met the ledge with none | taught jumps written at their landing, as the map-made routes and the bot already meant |
| c2a1b (PC) | stood under a shaft ladder's top point | the ladder is on the shaft's wall, never touched | before a climb the user walks into the nearest func_ladder |
| c2a1b (PC) | side-stepped at a shut door 10 s | no wait for a door a button opens | a moving door is waited for; a shut one gets 30 s with use |
| c1a1b's unreached map-made route | route began on a ledge, 10 places of 35,756 reachable | two `info_landmark`s share c1a1b's name and the route took the last; the engine (`CChangeLevel::FindLandmark`) takes the first in entity order | landmarks stored first-wins: the route reaches (2,802 units) and the taught route takes the demo's path. The entry floor searched down to 72 under the arrival box is kept but changed no route: the other 39 unreached stayed unreached |

The exits that "didn't fire": all five explained so far were live, and
the user was 26 to 780 units from them when forced, so they were stalls
on the way in, not exits that don't work.

Open: c2a1a's vent (82 units over the floor, a floor in the route that
isn't there to stand on; the old recording failed it the same way).

## 2026-12-23 evening: the PC as the bot's test bed

The PC build plays a taped run on the frame-count clock, about 1.5 times
real time beside the emulator, so every bot fix is now checked there
(`RP_TAPE_HOME=hl-tape-pciter cargo xtask hl-tape record from:N`); the
final tapes still come from the emulator. Each kind of put-on seen on the
PC and its fix:

| Where | What held the user | Fix |
|---|---|---|
| c1a2 lift doors | use pressed 79 units from the button; the game's use reaches 64 | steps within 56 of the button first |
| c1a2 vents, c1a4 | crouch jump only when the jump point itself was low; the taught route puts the crouch on the next point | the next point's low mark within 48 counts |
| c1a2 window, c1a2a ledge | a point up to 40 over the feet counted reached from under it, so the user never jumped | a point over 24 up is reached only up there |
| c1a4 ring | the runner rode the tram, the points 40 over the floor | a walk point over empty air is reached from under it; the bot drives trains |
| c1a2 soda room | doors between two points, opened by a scripted scientist | a door straight ahead is waited for 30 s |
| c1a0e pit | platforms circling a pit; the landing covered a moment at a time | the platform led by its velocity to the arrival |
| c1a1c lift to c1a2 | level change fired by the lift doors' netname, nobody walks into it | the route presses the free button and waits in the transition volume |
| c1a3a lift | the lift needs its inside button; the route rode it unpressed | a named lift's opener is planned like a door's |
| c2a1a vent, c1a3d, c1a2b | the next map's route began on another floor of the entry box | each visit starts where the last route left the user, carried by the landmark |
| c1a3a gap | jump judged 20 units short of the edge | the user runs to the lip and jumps once in reach |

Ruled out: the deeper entry-floor search (changed no route). The emulator's
chunk 1 left a corrupt tape (the run's time limit stopped the game mid
segment); a program's end now closes its open files, and chunk 2's card
checked clean with `cargo xtask card-check`.

## 2026-12-23 night: a real inventory, the map's own level changes

The bot gave itself the suit and every weapon at each map's start
(`give item_suit`, `impulse 101`). That isn't a player's game: Barney's
airlock in c1a0d waits for the suit to be picked up, which can't happen
while it's worn, and the HUD the X51v draws wasn't a real run's. Now
the user starts with nothing (god mode kept) and picks up what the
route passes.

A forced level change used the console's `changelevel`, which loads the
next map new and drops the inventory. Now it goes through the map's own
trigger: the user is stood inside it (the place found standing, ducked
or mid-air, from its bottom, middle and top), or a named one is fired
with `ent_fire <n> use` with the user inside its landmark's transition
volume, which HL requires. Of several triggers to the same map, the one
nearest the route's end is tried first (c1a4b's three doors to c1a4i).

| Run (PC, from c0a0) | Maps | Put-ons a map | Suit kept to |
|---|---|---|---|
| pc11 | 74 | 3.6 | c1a4b |
| pc13 | 41 | 3.3 | c1a4b |
| pc14 | 49 | 3.2 | c1a4f (then a loop in c1a4's hub) |
| pc15 | 76 | 3.9 | c2a4e (weapons taken at c2a3e, as the game does) |
| pc16 | 62 | 3.1 | c2a2g (stopped for the next fixes) |

Fixed on the way, each from a run's log: breakables hit at the part in
reach, with the button held and the crowbar taken out (14 of 68 whole,
then 2); ladders no longer "reached" mid-climb; things that spin or
carry in place aren't rides (c2a4e's machinery, 240 s waits until the
30-minute progress watchdog ended pc15); in water the route moves on to
the furthest point the user can see (c2a4b's current); a lift rising
under the user that the route doesn't ride is jumped off; fights take
the best weapon that can fire (HL's own CanDeploy decides); a point
overhead is approached facing where the route goes on (c1a2's vent
climb).

Open: falls off the route (28 in pc16; c1a1d's first ladder top still
drops the user), walls (47 put-ons after).

### The runner's own play, not the bot's steering (2026-12-24 morning)

Rule 0.

What others do (findings):

- Movement servers' replay bots (KZ, bhop, surf; e.g.
  [1ci/replay-bots](https://github.com/1ci/replay-bots)) record a
  player's run every frame and play it on a bot, and "teleport using
  position if replay goes out of sync".
- Half-Life's TAS tools ([bxt-rs](https://github.com/YaLTeR/bxt-rs))
  replay inputs open loop at a fixed frame time and say themselves that
  "longer recordings, especially ones that depend on the RNG, will
  eventually desync".
- Valve's benchmark is `timedemo`, a demo's playback; Valve's wiki warns it
  "may not reflect actual in-game performance" (the game's logic isn't run).

What the demos hold (measured, scratch reader of the 90-file pack): 250
frames a second (4 ms each), every frame the runner's place, speed, aim,
buttons and keys (forward/side 400s: a keyboard). 80 of the game's maps
have a visit; a map's visits are joined into tracks (a segment that
starts on an earlier one's track is its reload: the earlier is cut there).

Ours: the runner's track steers Gordon with the loop closed. Each frame
the runner's frame nearest the user (0.5 s back to 3 s ahead of the
last) is found, and the user is given the velocity that puts the user
on the runner's place 0.15 s ahead, looking where the runner looked,
with the runner's ducks and shots held and the jumps and uses pressed
when Gordon reaches the place the runner made them. A drift is steered
out every frame, never added up, so a teleport is not the method. Where
the world differs (a floor the runner stood on not there yet: wait at
the edge; 96 units off or 4 s with no way along: the route has the user
for 4 s, then the track is looked for again). Why it beats both: the
replay bots' teleport is the put-on we are getting rid of, and
open-loop inputs drift by design; a human's whole play, steered, is
neither.
