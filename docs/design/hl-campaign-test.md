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

## What would overturn it

- A replay on the X51v that does not take the same path as the play it
  came from, with code unchanged (then the tape misses something that
  decides the play, and that comes first).
- The streamed tape's reading costing the game measurable time (then it
  is read ahead in larger pieces between frames, and its cost is reported
  beside the numbers).
