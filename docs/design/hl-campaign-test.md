# Half-Life's whole-campaign test

The owner, 2026-12-11: "do you still think we can hit 30 average? i want
to be able to honestly advertize that", then "make that whole-campaign
test". Every Half-Life number so far is one scene's (the c1a0 walk, the
c1a0e cascade, a crowd fight); none says what a player sees across the
game. This test is the evidence for any claim made about the port.

## The core job

One number per kit that a stranger could check: the X51v's frame rate
across all of Half-Life's single-player campaign, played as a player
plays it, with the frames at the slow end said beside the average.

## What others do (findings, not the answer)

- **GoldSrc and Xash: `timedemo`** (read in Xash's
  `engine/client/cl_demo.c`, `CL_TimeDemo_f` and `CL_DemoReadMessage`).
  A demo is the server's messages to the client, as recorded. `timedemo`
  plays them back as fast as the machine can, one demo frame for each
  frame drawn, and prints `frames, seconds, fps`. The server, so the
  monsters' AI, the physics, the triggers and the scripted scenes, never
  runs: only the client and the drawing do. On this port the server's tick
  is about 15 ms of a crowd frame (R438), so a timedemo would flatter the
  fights most, where the port is slowest.
- **Quake's `timedemo demo1`** (id, 1996) made the habit: one fixed demo,
  one number, comparable between machines. Same limit: client only, one
  level.
- **Modern PC games and reviewers:** a built-in benchmark (a scripted fly
  through one or two scenes, e.g. the "benchmark" options of today's
  games), or real play captured with a frame-time tool (PresentMon,
  CapFrameX, OCAT) reporting the average and the "1% low" (the average of
  the slowest 1% of frames). Real play is the honest one but is never the
  same twice; scripted benchmarks repeat but show the scene chosen.
- **Console certification and Digital Foundry** measure frame rate over
  long stretches of real play and report the distribution, not only the
  mean, because players feel the drops.

## Borrow and beat

- Borrow from timedemo: one fixed input, played back on every kit, one
  number, comparable over time.
- Borrow from reviewers: real play, not a camera path; the average and the
  1% low; the slow frames counted.
- Beat both: the port's tape (R624, `rp_port::tape`) holds every answer
  that decides a play (the clock, the pad and stylus, the sound's clock,
  file results). Replayed on the X51v, the whole game runs again exactly
  as played (the server, the monsters, the scripted scenes, the sound
  mixing), not only the client. It is the same every time, like a
  timedemo, and it is real play, like a reviewer's capture. And it covers
  every map of the campaign, not one scene.

## The design

### The tapes: the campaign, played once

- The campaign is the 98 maps from `c0a0` (the tram) to `c5a1` (the end),
  in their chapters. The Hazard Course (`t0a0*`), the multiplayer maps and
  Uplink's (`hldemo*`) are not in it.
- The owner plays the campaign on the X51v in sittings of any length, a
  chapter or a few at a time, as he would play it anyway. Every sitting
  is recorded (`-rpdemo`): the tape (`.rpin`) and the demo (`.dem`) are
  written beside each other already (R624). The game's own saves carry
  the play from one sitting to the next.
- **The save a sitting starts from is kept with its tape.** The tape
  holds only how each file read came out, not the file; the game
  overwrites its saves as it goes, so a later replay would read another
  save and leave the tape at once. When a recording starts, the runner
  copies the save it loads (and the game's other files it writes in play:
  the autosaves) into the tape's own folder, by hash.
- His own sittings are the first measurement: each frame's real time is
  in the run log already. They are kept as the **baseline** of the kit he
  played on.
- A **campaign manifest** (`RetroPane/hl-campaign.txt` on the card, kept
  in the repo's `local/` beside the owner's game files) lists the tapes in
  order, each with its save to start from, its maps and its play time. A
  map no tape visits is said as missing, so "the whole campaign" is
  checked, not assumed.

### The replay on the X51v (the measurement)

- `rp_port::tape::Replay` runs on the X51v itself, read from the card in
  pieces (a sitting's tape is several MB; the game needs most of the
  RAM), answering the game's clock, input and sound calls from the tape
  and passing everything else (files, drawing, memory) to the device.
- The game's clock comes from the tape, so the play is the same frame for
  frame. Each frame's **real** time is measured beside it by the CPU's own
  timer, which the game never sees. A kit that draws faster finishes the
  tape sooner: frames divided by real seconds is that kit's rate for that
  play. This is timedemo's rule with the whole game running.
- A replay that leaves its tape (the game took another path: a code
  change that is not exact) stops at the call that differs and says where
  (the tape already does this). Its numbers up to there stand; the kit is
  marked not exact for that tape.
- **A replay writes only inside its own folder** (the shared card rule):
  the saves and autosaves the game writes in a replay go to the tape's
  folder, never over the owner's own saves; the kept starting save is
  read from there.
- Sound is mixed as in play (its cost counted) and played at 5% (the
  owner's rule for every test), or silent where the owner is not near.
- Replays run unattended (`cargo xtask hl-campaign`), a tape after
  another, overnight if needed (the owner's day/night rule); each writes
  its results to the card log as it goes.

### The report

For each tape, map and chapter, and for the whole campaign:

- **The average:** total frames divided by total real time.
- **The 1% low:** the average of the slowest 1% of frames.
- **Time under 20 fps:** the share of play time in frames slower than
  50 ms (the owner's floor, 2026-11-27).
- **The worst stretch:** the slowest second of play and where it is (map
  and time), so the next kit has a target.
- The whole campaign is weighted by **play time**, as a player
  experiences it, with each chapter's own line beside it so nothing hides
  in the average.

The report goes into `docs/reports/` per kit, the kit's commit named, and
beside the last kit's.

### What may be claimed

Only what the report shows, worded as measured, for example: "Half-Life's
whole single-player campaign, replayed from real play on a stock Axim
X51v: 30.4 fps average, 1% low 19.8 fps." Never a single scene's number
as the game's, and never a number from the emulator or the PC.

## Why ours wins

A timedemo leaves out the game's own work and covers one level; a
reviewer's capture covers what one player did once and can't be run
again. Ours is the player's real play, the whole game running, every map
of the campaign, repeated exactly on every kit on the real device, with
the slow frames reported beside the average.

## The build, in order

1. **The streaming replay:** `Replay` reads the tape from a file in
   pieces (a ring of a few KiB), on the X51v and the PC alike; guard tests
   that a streamed replay answers as the whole-tape one, across piece
   edges, on damaged and short tapes.
2. **The starting save kept with the tape** when a recording starts.
3. **The runner's replay mode** (`-rpreplay <name>`): the `Sys` given to
   the game answers from the tape and passes the rest to the device; the
   real frame times measured by the CPU's timer, outside the game's view;
   the result lines in the card log. Checked in the emulator against a
   tape recorded there (`emu-game --xash --rec`, then `--replay`).
4. **The manifest and the runner of runs:** `cargo xtask hl-campaign`
   reads the manifest, checks every campaign map is covered, loads each
   tape's save and replays it, collects the card log's lines.
5. **The report:** the numbers above, per tape, map, chapter and campaign,
   into `docs/reports/`.
6. **The owner's sittings:** his play, recorded. Until the campaign is
   covered, the report says how much of it is (maps and minutes) and
   claims nothing for the rest.

## As built (2026-12-12, R734)

- **Steps 2 to 5 are built** (commit cd979e8b and the fixes after it):
  `rp_port::bench` (the replay, the frames, the result line),
  `Taped::keeping_saves` and `bench::keep_first` (each save a sitting
  first touches, kept in `/rp-xash/<tape>.save` as it found it; the
  replay reads and writes only those copies, and a write to a save path
  spelled any other way is refused and counted), the runner's
  `-rpreplay <tape>`, and `cargo xtask hl-campaign build | run | report`.
- **No manifest file yet:** `run` takes the tapes by name, and `report`
  reads the campaign's maps from the owner's own maps folder (96 `c*`
  maps in his game, not the 98 written above), so coverage is checked
  against his game, not a typed list.
- **Where it runs:** the bench build of the runner on the bare X51v, under
  the loader, so the runs go on unattended one after another (a run under
  the OS ends in the OS, which only the owner can leave). Its own modules
  are in `rp-bench` on the card, so his Game Mode kit in `rp-xash` is
  never touched. It runs the game as Game Mode does in what it uses: no
  hot code on the SRAM, no locked I-cache lines (Game Mode has neither).
  What it does not have is the kernel under it; the same tape replayed
  in Game Mode (his tap, `-rpreplay` in the OS kit's `args.txt`) checks
  the difference.
- **Loads counted apart:** after a map's file opens, frames of 100 ms or
  more are its load until play's first quicker frame (`LOAD_US`); the
  stretch before any map is named `menu`. Timedemo and reviewers' tools
  leave loads out as well; the report gives the loads' time beside the
  numbers.
- **The first device replay** (2026-12-12, tape `rec-20261211-145533`):
  put, load, replay and the run's own end worked unattended, the run
  returned 0 and the card log closed; its results file was refused (fixed:
  held open from the replay's start) and its loads were counted as play
  (fixed above), so its numbers are not used.
- **Why replays left the tape, and the fixes (2026-12-12, runs 2-5):**
  the bench build ran out of file handles (16; the engine opens more
  while it loads: now 24 in the bench build); the engine's save paths
  are relative to its folder, so the kept saves were never made (paths
  are now made absolute first); a replay now works in a fresh
  `/rp-xash/replay.save`, emptied each time, its starting saves copied
  from the kept folder (else the owner's), a save deleted remembered so
  it is never copied in again; and a load reads the clock and the sound
  a different number of times on each run, so the replay keeps to the
  tape through those: a record of that kind the game didn't ask for is
  read past, a call of that kind with no record is answered from the
  replay's own clock (`Stream::lenient`, the counts in the results file).
  A key press, a mouse move or any other call is never skipped or made
  up: a replay that differs there still stops.
- **A load ends when the recording starts:** a sitting taped with
  `-rpdemo` records each map from its first frame of play, so the map's
  load runs until the game opens its `.dem` (run 4 counted its last four
  slow frames as play); a map loaded during a demo's playback uses the
  frame rule, and a run of 30 quick frames is play even if no `.dem`
  opens (the attract demo plays from the game's pak).
- **Run 6 (2026-12-12, all three tapes to their end):** the campaign's
  covered map c0a0 averages 25.5 fps (1% low 9.2, 27% of its time under
  20 fps); the Hazard Course's t0a0 33.0 and 28.1 on two sittings; all
  gameplay together 29.3 fps (3,100 frames in 105.8 s); the menus 44-45,
  the attract demo about 50. Two counting errors were fixed after it in
  `Frames` (a stretch's seconds now start at its first frame, and carry
  through a merge), so its "worst s" of 0 for the demo and two tapes'
  whole replays is that error, not a stall.

## The campaign bot (the owner, 2026-12-12)

The owner, 2026-12-12: "i am not going to finish all of HL on my pda,
put gordon in god mode and walk through all of the chapters while
solving the puzzles and killing the bad guys", and "use this Half-Life
campaign test to see why hl is slower in game mode then just regular".
The tapes above need a human to play all 96 maps; he won't, so the
campaign is played by our own bot instead, and its play is what every
kit replays.

**What he carries (2026-12-23):** god mode, as asked, and nothing else
given. Until K13 the bot sent `give item_suit` and `impulse 101` on
every map: the suit, every weapon and a battery from the tram ride on.
With a suit on, c1a0d's locker suit can't be taken, the trigger chain it
starts (Barney's retinal scan) never ran and the airlock never opened;
and the intro was drawn with a HUD and weapons it has none of, so the
frames timed on the X51v weren't the game's. Now he takes the suit where
the game hands it over (the route maker plans it first, the speedrun's
path joins after it) and every weapon lying in reach of his way, as a
player does. Claude's call (the owner's delegation 2026-11-30).

### What others do (findings, not the answer)

- **No bot plays Half-Life's single-player campaign** (searched
  2026-12-12): the known bots (HPB bot, jk_botti, both Bots-United) are
  for deathmatch. They walk waypoint graphs, which jk_botti can build by
  itself from where players walk, and they fight, but they know nothing
  of buttons, locked doors, lifts or scripted scenes.
- **Tool-assisted speedruns** (Bunnymod XT's `.hltas` scripts) do finish
  the whole game from a fixed input file, but only on Valve's GoldSrc
  builds (BXT patches that exact binary in memory, not Xash), and their
  routes are built on exploits (bunny hops, gauss boosts, skipped
  sections): not a player's play, and not drawn as a player sees it.
- **`timedemo`** (above): client only, no game logic.

### Ours

- **Routes made from the maps, not by hand.** A tool on the PC
  (`cargo xtask hl-route`) reads each campaign map's BSP from the
  owner's own game folder: its entities (the start or the landmark it
  is entered by, the `trigger_changelevel` it leaves by, every
  `func_button`, `func_door`, `func_plat`, `multisource`,
  `multi_manager` and the `target` chains between them) and its player
  hull (`hull 1`, the box the player collides as). It finds the walkable
  path from the entry to the exit; where a door or lift on the path is
  opened only by a chain of other entities, it follows the chain back to
  the button or trigger that starts it and puts that on the route first.
  The result is each map's route: points to walk to, with what to do at
  each (use, jump, duck, wait for a lift or a door, wait for a scripted
  scene to end).
- **The puzzles the entities can't say** (a crate to push, a ladder to a
  ledge, the Blast Pit's three systems, the Xen jumps, a lift that must
  be ridden twice): a short exception file per map, our own data, checked
  in, written only where the generated route fails on the PC.
- **The bot plays through the game's own input**, so the whole game runs
  as for a person: it builds each frame's movement command where the
  client builds the player's (the engine's `CreateMove`), with
  `god` on (Gordon can't die; monsters still attack him, and their AI,
  the physics and the scripted scenes all run). It walks the route,
  turns to and fires at the nearest hostile it can see (switching
  weapons when one runs dry, picking up what it passes), and presses
  use at the route's buttons. Built only into the bench and test
  builds, never into a kit for play.
- **Never stuck forever:** if it makes no progress to the next point for
  10 seconds of game time, it is moved there directly, and the move is
  counted. The report names every assisted map and how far it was moved;
  the target is none.
- **Made on the PC first.** The PC build of the port (`ports/xash/pc`)
  runs the bot through all 96 maps far faster than the X51v, with the
  game's frame time fixed, until every map reaches its exit unassisted
  (or its assist is said). Then the X51v.
- **Played once, replayed exactly.** On the X51v the bot plays the
  campaign once per change to the game or the routes, recorded on tape
  as the owner's sittings were (R624, the starting save at each map
  kept). Every kit then replays those tapes, so each kit's numbers come
  from the same frames, and the bot's own cost is not in them. The
  bot's cost a frame is measured on the recording run and said.
- **Game Mode against bare, like for like** (the owner's second ask,
  R734): the same campaign tapes replayed on the bare runner and started
  by the OS in Game Mode. First the replay in Game Mode is made to keep
  the game's clock to the tape as the bare one does (in Game Mode it
  read past about 50,000 clock and sound records and answered about
  86,000 calls itself, 0-3 bare: that is found and fixed first), so both
  play exactly the same frames. Then the difference per map, and the
  stage clock (the game's own `host`, server, client, drawing and sound
  times, both modes) says where any difference is spent.

### Why ours beats the originals

A deathmatch bot wanders; a TAS skips the game; a timedemo runs no game.
Ours plays every map of the campaign from its entry to its exit with the
whole game running, fights what a player fights, is generated from the
maps themselves (so a mod's maps get routes too), and is replayed frame
for frame on every kit, in both modes. What it gives up: it moves and
fights more directly than a person, so it is labelled the bot's play,
and the owner's own sittings stay usable beside it.

### What would overturn it

- A map whose exit no generated or excepted route reaches without
  assistance (then the assist is reported, and that map's number is
  marked).
- The PC and X51v disagreeing on a route (the game's floating point is
  emulated on the X51v): routes are checked on the X51v's recording run,
  where an assist is counted the same way.

## What would overturn it

- A replay on the X51v that does not take the same path as the play it
  came from, with code unchanged (then the tape misses something that
  decides the play, and that comes first).
- The streamed tape's reading costing the game measurable time (then it
  is read ahead in larger pieces between frames, and its cost is reported
  beside the numbers).
