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

## Run 431a (his crowd play, 5% volume, 2026-11-27)

R430's server levers plus `-rpplayopens`. The card log filled at 256 KiB
(1,545 "read in play" lines), so the last ~30 s are lost: 4,500 frames,
211 s of play.

| | 430a | 431a |
|---|---|---|
| Average | 24.8 fps (5,750 frames) | 21.2 fps (4,500 frames) |
| Frames over 50 ms | 1,157 | 1,574 |
| Frames over 100 ms | 62 | 94 |
| Worst | 1,136 ms (autosave) | 1,155 ms (autosave) |

Not a like-for-like play: frames 751-1250 (35 s) stood at one spot in the
thick of the crowd at 13-16 fps; 430a kept moving. The server levers held
exact on the device (point contents: 0 differing; 43-80% remembered in
the crowd). The server's load in the crowd is far above the emulator's:
167-223 traces a frame looking at 2,774-3,864 entities (emulator 13 and
266).

**What was read from the card in play (the lever 1 question, answered):**
218 opens, 94 files, 10.5 MB in 1,545 reads.

- **Sounds: 198 of the 218 opens.** The same WAVs read again and again:
  `fvox/_comma.wav` 22 times, `hgrunt/clik.wav` 21, `fvox/fuzz.wav` 14,
  the alien slaves' words 2-9 times each. The engine lets a sound go
  after it plays and reads it again the next time a sentence uses it.
- **The menu's logo pictures**, 12 TGAs of 275 KiB (3.3 MB) at 75 s: the
  menu was opened in play, and the engine read them from the card then.
- One model (`hgrunt03.mdl`), and the save's three files at the autosave.

**New in the samples:** `rp_time_us`, the port's clock, is 10.6% of the
slow frames (430a 5.0%). The clock does no waiting; it is called very
often (R431's monster think budget asks it around each think, and 1,555
thinks were put off in this run). The alien slaves' route search took up
to 600 trial walks to start one chase (75 such logs; 430a 52).

## The levers now (from 431a)

1. **Sounds stay in memory once read**, within the map, and the map's
   sentence words read at load: the same WAV is never read twice.
2. **The menu's pictures read at the game's start**, or kept once read.
3. **The autosave in pieces** (1,155 ms, unchanged).
4. **A cheaper clock:** count its calls, then read the timer once a think
   pass, not around each think.
5. **The route search's bursts:** the slave's 600-walk chases, spread
   over frames as the think budget does.
6. The card log's own cost: `-rpplayopens` writes a line per read; the
   next kit counts the reads, not a line each.

## Built for the next run (431b), the owner's go 2026-11-27 ("Yes, build it")

1. **Sentence words kept within the map** (`s_vox.c`, `VOX_FreeWord`).
   Every sound read in 431a's play was a sentence word (`sentences.txt`:
   the soldiers' radio, the announcer, `FAR_WAR` distant gunfire). The
   vendor frees a word that wasn't precached as soon as it has played;
   ours keeps it until the next map's registration frees what that map
   doesn't name, under a 4 MiB budget (past it, the vendor's free). Same
   file, same samples. `-rpnovoxkeep` turns it off. Counted: words read,
   kept, freed, KiB kept.
2. **The plain clock** (`rp_clock_us`, `hal/cabi`, `ports/sys`). Run
   431a's "clock" share wasn't the clock: `rp_time_us` also wakes the
   mixer, reads the pad and pumps the screen when they're due, and the
   samples land on it. The server's and the game's think-budget timing
   (two to four reads a think) now read the clock alone; the frame's own
   reads still pump. Counted: calls of each a frame. Test:
   `the_plain_clock_follows_now_us_and_pumps_nothing`.
3. **The save, measured first.** The 1,136/1,155 ms frame has 124
   samples for 1.1 s: the rest was spent inside the port layer with
   interrupts held, writing the save's files to the card (about 430 KB:
   `c2a5f.HL1-3` and `autosave.sav`). The data goes in 32 KiB pieces
   already, so the time is the file system's own sectors (reserve, temp
   entry, table, commit) or the card's write latency. The runner now
   logs each written file's close in play (`put in play`: bytes, ms,
   card reads on the way). The fix depends on the split: a write-behind
   (the file kept in memory and put on the card a piece a frame, reads of
   it served from memory) if it's the writes; fewer metadata sectors if
   it's the file system's.
4. **The run log:** a read in play gets a line only when it took more
   than one card command (431a's 1,545 lines filled the log).

Not built, with the reason:

- **The alien slaves' route search:** its largest start, 600 trial
  walks, is about 40 ms at run 317's 0.067 ms a walk: under the 50 ms
  line on its own; the cover search already stops at 300 walks a think.
  It counts toward a hitch only when it lands with other work.
- **The menu's logo pictures:** read when the menu opens (not in play);
  keeping them costs about 3.3 MB of memory.

## Run 431b (his crowd play, 5% volume, 2026-11-28)

Card log `port-runner-0503` (`local/half-life/run431b-card.log`), samples
and profiles in `local/half-life/run431b/`. The samples' room filled at
75 s of play (the run's last 155 s have none).

| | 430a | 431a | 431b |
|---|---|---|---|
| Frames, average | 5,750, 24.8 fps | 4,500, 21.2 fps | 4,250, 18.2 fps |
| Frames over 50 ms | 1,157 | 1,574 | 1,801 |
| Frames over 100 ms | 62 | 94 | 314 |
| Card reads in play (lines) | | 1,545 | 66 |
| Card opens in play | | 218 | 110 |
| Route searches logged (trial walks in them) | 52 | 74 (24,083) | 300, the log's cap (146,613) |

What the levers did:

- **Sentence words kept:** 44 read, 96 kept, none freed, 1,764 KiB kept;
  no word was read twice. The opens left are each word's first read, the
  menu's logos and the save's files.
- **The plain clock:** `rp_time_us` fell from 10.6% to 4.7% of the slow
  frames' samples (26-31 reads a frame with the pumps, 29-62 alone).
- **The save, timed** (frame 2408, 1,151 ms): four files, 756 ms in their
  closes: 184,711 bytes in 237 ms, 4 bytes in 127 ms, 29,548 in 137 ms,
  219,352 in 255 ms. A file costs about 125 ms whatever its size (the
  reserve, the old file's removal, the commit: each a few single-sector
  writes), and about 0.6 ms a KiB on top. So the fix is in the file
  system's own writes a file, or in spreading them over frames; not in
  the data.

Why the average fell (measured, not the levers): the play met far more
blocked chases. Of the 300 logged route searches 273 are an alien slave's
Chase Enemy (task 8), 300-480 trial walks each, the same counts again and
again (477, 305, 477, 305: the same search repeated with nothing changed).
The six slowest sampled frames (287-336 ms): five are 46-56% the server's
traces and 25-28% float helpers called from them (`RP_HullCheckQ`,
`SV_ClipMoveToEntity`, `World_MoveBounds`, `RP_TraceContents`,
`SV_ClipToEntity`, `SV_WaterLinks`, under `pfnWalkMove`); one is 85% card
reads. Frame 332 (337 ms) holds 865 logged trial walks: about 0.3 ms a
walk in the crowd, against the 0.067 ms (run 317) that R318's budget of
300 walks a think assumed. And that budget stops a search only between
its attempts, each monster has its own, and after three stops a search
runs out in one think. The monsters' thinks were over their 10 ms a frame
in 829 frames, 110 ms at the most. The play differed from 431a's too (the
fight began at once), so the two averages do not measure the levers.

This is R432's sheet: [r432-route-search-time.md](r432-route-search-time.md).

## The save's freeze: the card's writes held back (built 2026-11-28, the owner's "Add save fix first")

ADR-0039 (the port layer), ADR-0005 and ADR-0013 (the SD driver and the
FAT volume: one new call each, nothing of theirs changed).

**Measured (431b, frame 2408, 1,151 ms).** By the log's two clocks: about
115 ms building the state, 501 ms closing its three files (237, 127,
137), 190 ms between them and the packed file (the header, the folder
listed, the old save deleted and the last renamed: card writes too, not
timed as files), 60 ms reading the three files back from the card, 255 ms
closing the packed file. A close is about a dozen single-sector writes of
the file system's own (the FAT's two copies, the free count, the entry
that reserves the file, the old file's entry and clusters, the new
entry), and the card stores a sector in about 10 ms (61.5 ms the slowest
seen, `docs/hw/sd.md`) while the processor waits: a 4-byte file took
127 ms.

**What others do (findings).** The engine writes through the C library
and waits; a 1998 PC's disk cache hid it. Windows Mobile and Linux hide
it with a buffer cache of megabytes and a thread that writes it out
later. Dell's SD driver waits for every block (as ours did). Today's
consoles write a save from a background thread.

**Ours** (`ports/sys/src/behind.rs`, `Behind`; the runner's `Card`):

1. Under the file system, a ring of 2,048 sectors (1 MiB). While the
   game plays, a sector the file system writes goes into the ring, in
   order, and the write returns at once. A read finds the newest copy of
   a queued sector in the ring first, so the file system never sees a
   card that lags it; the three state files the engine reads back to
   pack are answered from the ring without a card command.
2. From the game's clock reads, at most every 33 ms (one a frame; the
   first build hung it on the frame's draw call, which a run with the
   chip's drawing off never makes: found in the emulator), the runner
   pumps: if the card is free, the next
   piece goes. A single sector is **sent and the card left to store it**
   (`SdCard::send`: the same registers in the same order as the card
   log's writes, which have run that way on the X51v since 2026-10-22,
   quality audit C59); the next pump looks at the controller's
   programming-done bit, and only when the card says ready does the
   sector leave the ring (a store that failed is sent again; eight
   refusals give the card up and the game's next write fails, said in
   the log). A run of sectors (a file's bytes) goes as one write whose
   length is fitted to 3 ms a frame from its own measured time
   (`behind::fit`: halved when over, doubled when under half, 1 to 64
   sectors), so it fits the card in the slot, not the owner's card
   measured once.
3. The card sees exactly the writes it would have, in the same order,
   only later. So at every moment it holds a state the node layer's
   power-cut rules already cover: a save that has not all reached the
   card is the old save, whole. The window is a few seconds of play
   after the save.
4. Nothing can get worse than before: a full ring writes its oldest
   sectors at once; more than 96 card reads with no frame between them
   (a level loading) empties the ring first; the program's end empties
   it and waits for the card before the loader has it back.
   `-rpnobehind` gives the old way.

**Why it beats the vendor way:** the frame that saves pays for the
game's own work and a copy into RAM, not for the card; the card's
storing time, which no software can shorten, is spent while frames are
drawn. No thread, no megabytes of cache, no change to what is on the
card or in what order.

**What it does not remove:** the 115 ms the game takes to build the
state (the entities walked and written field by field), and the card
reads the closes make on the way (17, 9, 4 and 18 in 431b; those the
ring cannot answer). The save's stages are timed in the next run's log
(`rp-save: R431 the save's stages`), so what is left is named by
measurement.

**Checks.** 10 host tests (`cargo test -p rp-port behind`): the order
kept, reads answered from the ring, a busy card never given a command by
a pump, a failed store sent again, a dead card given up, a full ring, a
load's reads, and 12 mixes of 4,000 random writes, reads, pumps and
emptyings against a card written at once (every read and the final card
the same). One host test for the driver's `send`. **Emulator** (rp-v0.35.0, `-rpwalk -rpautosave` on c2a5f: two autosaves
asked at 12 s and 24 s of play; its save folder holds four other maps'
state files, so its packed file is 703 KiB against 431b's 219):

| | Before (the same run, first build: the pump never ran) | With the ring |
|---|---|---|
| The map's state file's close (178 KiB) | 178 ms, 5 card reads | 3 ms, 3 card reads |
| The 4-byte file's close | 5 ms, 4 card reads | 1 ms, 0 |
| The third file's close (10 KiB) | 14 ms, 4 card reads | 0 ms, 0 |
| The map's state file read back | 5 card commands | from the ring, none |
| The packed file's close (703 KiB), first save | 676 ms | 2 ms, 1 card read |
| The same, second save 12 s later | 736 ms | 566 ms: the ring still held the first save and filled |

Over the run 4,941 sectors were held back, 863 sectors of reads answered
from the ring, no write refused, and at the end the 2,030 sectors left
were written before the loader had the card back; the PC's check of the
card afterwards found all 4,289 of the game's files the same byte for
byte. The emulator's times are the PC's: its pumps sent 1.6 sectors each
(a run of sectors is slow there, so the fit fell to one), which is why
the first save was still in the ring 12 s later. On the X51v a KiB took
0.6 ms in 431b's closes, so a run should hold at 8 sectors or more and
434 KiB take a few seconds; the run's `behind:` lines say what it did.

The emulator's card
stores a block at once (`docs/hw/emulator.md`: programming is not
modelled), so the emulator shows the order and the counts, not the
times.


## Run 432b (X51v, 2026-11-28): the player stood still, so no crowd and no save

Kit 432b (0ec22168) ran its 240 s on the X51v, but no button press
reached the game (the log has none of the "button N pressed first" lines
run 431b has nine of) and the player stayed at the start place (528 2672
-1659) for all 9,750 frames. The input code is the same as 431b's. So
this run measured the map standing still, not the crowd, and the game
never made its autosave.

- 42.0 fps over 9,750 frames; 5 frames over 50 ms, none over 100 ms, the
  slowest 79.0 ms (frame 839). Not comparable with 431b's 18.2 fps (a
  fight).
- The held-back writes: nothing was written in play. At the game's end
  1,397 sectors were held back (its closing files, one of 600 KiB), 6 went
  to the card by the send-and-leave write (6 pumps, 1 ms in all, the
  slowest 389 us), 1,391 were written at the end, 0 refused, 73 read
  sectors answered from the ring, the most held 1,364 of 2,048.
- No `rp-save:`, `rp-search: R432` or `rp-step: R432` line: neither fix
  was exercised.

R431 and R432 stay open for a played crowd run.

## Run 432b played (X51v, 2026-11-28): the crowd fight with both fixes

The same kit (0ec22168), played by the owner: the crowd fight on c2a5f,
through the autosave. Log and samples: `local/half-life/run432b/`.

| | 430a | 431a | 431b | 432b |
|---|---|---|---|---|
| Average fps | 24.8 | 21.2 | 18.2 | 23.2 |
| Frames | | 4,500 | 4,250 | 5,250 |
| Over 50 ms | 1,157 | 1,574 | 1,801 | 1,454 |
| Over 100 ms | 62 | 94 | 314 | 62 |
| The save's frame | | | 1,151 ms | 218 ms |

The plays differ run to run (a fight is not a script), so the averages
compare loosely; the counts over 100 ms and the save's frame are the
clear changes.

- **The save:** 218 ms (frame 3353). Its stages: the state and its files
  111 ms, the header and the old saves moved down 28 ms, the packed file
  48 ms. The three closes took 31, 0 and 1 ms and the packed file's 28 ms
  (431b: 501 ms and 255 ms). What is left is the game building the save.
- **The queue:** 2,273 sectors held back over the run, 0 refused, 524
  read sectors answered from it. It drained one sector a frame: a run of
  several sectors waits for the card (the slowest turn 12 ms), so the
  fitted run fell to one and stayed there; 629 sectors went in 618 turns
  (197 ms in all) over about 21 s. Then the 2700G's reset (below) re-read
  its textures, and the 281 sectors still queued were written at once in
  that already-slow stretch. Changed after this run, not yet run: the
  card's turn comes every 11 ms (about one sector's storing time) instead
  of every 33 ms.
- **Route searches (R432):** 290 searches stopped inside a trial walk,
  166 walks gone on with; of 68,586 trial steps counted, 25,582
  remembered, 0 remembered and differing.
- **The slowest frames now**, by cause: the 2700G's render hangs and one
  full reset and rebuild (frames 3935-4113: 461, 309, 217, 469, 448, 326
  ms; 36 render hangs in the run, 431b had 27 and no reset); the fight's
  start (frames 578, 579, 620, 621, 700: 216-358 ms, alien slaves' Chase
  Enemy searches in the log beside them); the save (218 ms).
- **The many frames of 50-90 ms:** 897 sampled, 66 ms on average, with
  no one hot part (the clock read 5.5%, float adds 4.9%, the hull check
  2.4%, the step frame 2.4%, sound 2.4%, the rest under 2.3% each: the
  crowd's drawing and physics together).
- The samples' room filled at 126 s of play: the last 114 s (the save and
  the chip's reset) are not sampled.
