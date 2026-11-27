# R431: Half-Life's hitches, every frame above 20 fps (rule 0 sheet, 2026-11-27)

The owner, 2026-11-27: "we need to work more on smoothing out the
slowdowns ... lets get rid of the single digits frame rates and try to
limit the slowdowns to like 20 fps at the slowest", then "the goal is
still 30-40 fps average but keep the hitching above 20 fps". So two
targets: **a 30-40 fps average, and no frame slower than 50 ms.**

## What is measured (run 430a, his crowd play on c2a5f, 5,750 frames)

- Average 24.8 fps.
- **1,157 frames over 50 ms (20%), 62 over 100 ms** (single digits),
  the worst 1,136 ms, then 442, 338, 332, 313, 311 ms.
- The 12 worst frames, sampled one by one:

| Kind | Frames | What the samples show |
|---|---|---|
| **Card reads in play** | 230, 442, 338, 182, 311 ms | 64-74% of the frame in the runner's `read` (buffered file reads, `fread`): something loaded from the card mid-fight. The R425 PVRTC textures were placed from the card during play (21 to 56 since the start) and R335's texture ring rebuilt 4-80 textures between reports. Which files exactly isn't known yet. |
| **Monster trace bursts** | 200, 234, 170, 162, 222 ms | `RP_HullCheckQ`, `SV_ClipToEntity`, `RP_TraceContents` and float adds: many monsters' moves and route checks landing in one frame. |
| **The autosave** | 1,136 ms | `CSave::WriteFields`: the game's save at 2:38 (177 KiB of data), built and written to the card in one frame. |
| **Looking up a file** | 237 ms | `FS_FindFile_WAD`, `strchr`, `strlcpy`: a name searched through the WADs. |

- The other ~1,100 slow frames are 50-80 ms: the crowd's steady CPU cost
  (models' bones and lighting about 16%, traces about 12%, float helpers
  about 21% of a slow frame).

## What others do (findings, not the answer)

- **Half-Life on the PC (2000s):** loads sounds and textures on first use
  and saves in one frame. It hitched too, but a PC read a file in a few
  ms; our card takes 100-400 ms for the same file.
- **Today's console and mobile engines:** nothing is read from storage in
  the frame. Assets the level can need are read at load or streamed on a
  background thread with a budget per frame. Saves snapshot the state
  fast, then write it in the background. AI work is spread over frames
  under a time budget.

## The levers (ours)

Each keeps the game, its look and its sound the same.

1. **No card reads in play (the 100-440 ms hitches).** The next kit logs
   every file opened and every card read once play starts
   (`-rpplayopens`, already in the runner), so the run names each file.
   Then everything the map can need is read while the map loads, as R428
   did for the model levels: the map's PVRTC textures, its sounds, and
   anything else the log names. Memory: 37 MiB of heap at the map's
   start; the cost goes in the sheet before it's built.
2. **The autosave (1.1 s).** Find its split: the game's state written
   into memory (CPU), and the file written to the card. The write can go
   to the card a piece a frame after the save is made in memory, so the
   frame only pays for the snapshot.
3. **Monster trace bursts (160-234 ms).** R430's server levers (the box
   test before the filters, the world's point contents remembered: 86%
   found in the emulator, 0 differences) cut each trace; the burst's
   count of traces is the game's own AI and stays.
4. **The file name search (237 ms).** A name looked up in the WADs on
   the play's path: found by `-rpplayopens` and the samples, then a
   lookup table at load.
5. **The steady 50-80 ms crowd frames (the average).** The models' bones
   and lighting next (the biggest share), then the float helpers.

## The order

One kit, one run: R430's server levers, plus `-rpplayopens` on the line.
The owner plays the crowd as before. That run measures the server levers
and names every card read in play. Then levers 1, 2 and 4 are built in
one kit for the next run.

## What would overturn this

- The reads in play turn out to be something that can't be known before
  it's needed (a file chosen in play): then a reserve read ahead in
  small pieces between frames, not at load.
- The memory to hold a map's textures and sounds isn't there: then the
  rarest assets stay on the card and the common ones load at the map.
