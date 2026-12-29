# Screen capture: record what is drawn, not the pixels

2026-12-06

Status: research and design only (reminder R554). Nothing built.

## Why the usual way can't work here

Every modern recorder is a pixel pipeline feeding a **hardware video
encoder**: Android's MediaProjection hands a virtual display to MediaCodec,
iOS's ReplayKit and Windows' Game Bar the same through their H.264/HEVC
blocks. The X51v has no encoder: the 2700G's MVED1 only decodes
(docs/hw/2700g.md). Measured on this device:

| Path | Speed | One 480 x 640 RGB565 frame (600 KB) |
|---|---|---|
| CPU reads of 2700G memory | ~12 MB/s (docs/hw/2700g.md, rp-cs3bus) | ~50 ms |
| SD card writes, single-block FIFO | ~1.7 MB/s (docs/hw/sd.md) | ~350 ms |
| SD card reads by DMA | 8.2 MB/s | (for comparison) |

Raw frames would reach about 3 fps and take the bus the GPU and the screen
need. A software encoder (MJPEG, let alone H.264) on the PXA270 would take
most of the CPU at 480 x 640. So **real-time pixel recording is wishful
thinking on this hardware**; recording at the screen's full rate is not.

## Ours: a draw recording, made into video on the PC (or later on the X51v)

Everything RetroPane shows passes one point: the graphics service
(`services/graphics`). Apps and the shell hand it small command lists
(`rp_draw::Frame`, at most 256 commands and 1 KB of text, ~6 KB at its
fullest), the carousel hands it 3D scene jobs, and it moves the display's
planes. The same lists already render on the PC, bit-checked against the
X51v (the emulator checks and `ui-preview` draw through `rp_mbx_render`'s
model). So the recorder keeps **what was asked to be drawn**, not what
was drawn:

1. **On the X51v (the cheap part).** At the graphics service's door, each
   frame's command list, the 3D jobs, the planes' moves and a time stamp
   go into a RAM ring, each list stored as its difference from the last
   (most frames repeat most commands), then compressed. A picture is
   recorded once, by content hash, or by file name when it came from the
   card (icons, wallpapers). Audio as the mixer's events (which sound,
   when, how loud), not samples. The ring goes to the card in 32 KB
   writes when the loop is idle. Estimate before any measurement: ~1 KB a
   changed frame after the difference, tens of KB/s at 30-60 fps, a few %
   of the card's bandwidth and under ~1-3% of the CPU (the card's writes
   are the CPU's own until SD DMA writes land; then ~0). A screen that
   doesn't change records nothing.
2. **On the PC: `cargo xtask capture <file>`.** The recording replays
   through the same renderers at its time stamps, frame for frame, into
   an MP4 (H.264 or AV1 by ffmpeg) at the panel's exact pixels: lossless
   to the eye, 60 fps, no encoder artifacts a device encoder would add.
   Upscaled cleanly for sharing.
3. **Later, on the X51v itself.** While charging or overnight, the same
   replay renders off-screen on the 2700G and is encoded slowly into a
   Motion-JPEG `.avi` that plays on the device and on any PC: the cost
   moved to a time it costs nothing.

**Why it wins:** the recording costs bytes per frame instead of 600 KB,
so it runs at the screen's full rate with almost no load, and the video
it becomes is better than a phone's real-time encode. Others who capture
this way: Skia's `.skp` picture recordings (Chrome, Android), browser
session replay (rrweb records page changes, not pixels), apitrace and
RenderDoc (graphics calls), and games' replay files (Doom's `.lmp`,
Quake's `.dem`).

## Where the PC's part lives: LegacySync (2026-12-06)

The PC's half is a job of **LegacySync** (ADR-0028, `pc/legacysync`), not
a tool of its own: it already talks to the X51v over the cradle and moves
its files, and it is Rust in this repository, so it links the renderers
(`rp_draw`, `rp_mbx_render`'s model, the 3D core's) as libraries, the
same code the emulator checks hold to the device. Docked, it finds new
recordings, makes them MP4s in the PC's Videos folder with Windows' own
encoder (Media Foundation's H.264, on the PC's GPU: no ffmpeg to ship),
and says so. The whole-device replay needs our QEMU fork: downloaded
from our releases the first time a recording asks for it, never bundled.
`cargo xtask capture` stays the developer's door to the same library.

Each recording names the OS build that made it; LegacySync renders only
with that build's renderer and otherwise says plainly that it needs
updating, never a subtly wrong video.

## Games

A port drawing 3D every frame sends far more to its driver than the
shell does, and texture uploads besides: recording its command stream
would be megabytes a second. Two better ways, both to measure:

- **The engine's own demo.** GoldSrc records `.dem` files (`record`,
  `playdemo`), the game state a frame, a few KB/s. Xash3D is likely to
  keep it (to check). Rendered on the PC by the same engine at the
  device's settings: the same play, not pixel-identical to the 2700G's
  look.
- **Pixel-identical:** the same demo replayed on the X51v image in the
  emulator, rendered offline frame by frame (slow, exact).

### R570: recording through a game (run os-0010, 2026-12-06)

Today a game's start ends the recording (R561's fix: nothing lost).
The plan, Claude's call, worked in this order:

1. **Measured first (rule 0):** the port's demo (`record`, Xash3D's
   `cl_demo.c`, built in) written through `ports/sys/src/files.rs` (writes
   work in Game Mode: one file at a time, in a room given up front) on the
   X51v at the kit's settings: its bytes a second and its frame cost, against
   R293's HL budget (22.2 ms). The 3D jobs' stream measured beside it.
   Found reading the engine (2026-12-06): `record` refuses unless the
   level spooled its header (`CL_StartupDemoHeader`: `demoheader.tmp`,
   opened read-write at every level's connection) and the client is
   active; the demo itself is a second file written at once. The port's
   files (`ports/sys/src/files.rs`) keep several written files at once
   in one room and read a `"w+"` file back (fixed 2026-11-15; an earlier
   note here said one at a time, wrong: corrected 2026-12-06 reading the
   code), so the header works as it is. What does not: a written file
   stays whole in the room until it is closed, and a demo grows for the
   whole game. Ours: the header as it is (a few KB, in the room), the
   demo written straight into a run claimed whole up front as the
   recorder's (R573), a sector at a time, cut at the end.
2. **The hand-over:** a recording running when Game Mode starts asks the
   port (the runner's arguments, as `-rpvol`) to record a demo beside the
   recording (`Recordings/<name>.dem`) from the map's first frame; the
   OS's part is flushed and marked (an event naming the demo), and on
   the way back the OS's recording goes on in the same file.
3. **LegacySync joins them:** the OS's frames, then the game's span made
   from the demo (the PC's own Xash3D build at the X51v's settings,
   `playdemo` with its frame capture; or the emulator's pixel-exact way),
   then the OS's frames again: one video.
4. **The check:** an emulator tour that records, starts the engine demo
   map, returns, and finds the game's span and both OS parts in the video.

### R570's build, piece by piece (Claude's call)

Worked out reading the engine and the port (2026-12-07):

- **Starting the demo needs no engine patch.** The port's platform layer
  (`ports/xash/platform/in_rp.c`, `Platform_RunEvents`, called every
  frame) already reads `cls.state`; with `-rpdemo <name>` it queues
  `record <name>` once each time the client turns active (the map's first
  live frame), and `record <name>-<n>` after a level change if the engine
  stopped the last one. One ask per active span, so a refusal never
  repeats every frame.
- **The demo's file is streamed, not kept.** The engine writes a demo in
  order and seeks back once, at `stop`, to rewrite its header (Xash's
  own, packed: "IDEM", protocol 3, the directory's offset at byte 212;
  `cl_demo.c`, `CL_StopRecord`; GoldSrc's 544-byte "HLDEMO" header is not
  what it writes: emu-game --rec read the wrong one first, 2026-12-07). The port's file layer gets a streamed
  kind for `.dem` files, given only with `-rpdemo`: the file's clusters
  claimed up front (`node_reserve`, one run where the card has one; 64 MiB,
  then less if the card is short), its first 1 KiB kept in RAM until the
  close, everything after it sent in 4 KiB sector pieces through the
  game's write-behind ring (R431's `Behind`, so the card's ~10 ms a write
  never stops a frame), and at the close the head written, the claim cut
  to what was written (`node_cut`, new in rp-fat for FAT and exFAT: the
  clusters past the end freed before the name goes on), then the name
  committed. A power cut mid-game leaves a pending reservation, which the
  node layer's start-up check frees (no half file under a name).
- **Power held ends the game gracefully** (built 2026-12-07): the
  kernel's watch sets the board page's quit word (`BOARD_QUIT_WORD`,
  the caches cleaned for the game's view of it) and the runner hands the
  game one `RP_EV_SYS`/`RP_SYS_QUIT` event; Xash's platform layer stops
  the demo (its header and directory written) and quits, the game's own
  way back (ADR-0039 rule 9). A game that hasn't ended 8 s after the
  ask is ended by force as before (the log says which). emu-game --xash
  --rec holds Power mid-map and checks the demo whole (its directory the
  file's last bytes) and the OS recording replayed around it.
- **What this beats:** a PC game recorder (Xbox Game Bar, ShadowPlay)
  encodes the frames on a GPU block the X51v doesn't have; Windows
  Mobile had none. The engine's demo is a few KB/s of the server's
  messages, so the game's frame budget pays only the copy into a buffer.

## Sound and the game's counter: rule 0 (2026-12-08)

- **What others do (a finding):** Windows' Game Bar, NVIDIA ShadowPlay,
  Android's screen recorder and the consoles tap the mixer's output and
  encode it live (AAC or Opus, 128-192 kb/s) beside a hardware video
  encoder, and a game's counter is whatever pixels were on screen. The
  X51v has no encoder: AAC on a CPU with no FPU would take a large share
  of the 624 MHz, and even raw PCM (44.1 kHz stereo, 176 KB/s) is a tenth
  of the card's 1.7 MB/s, written for the whole game.
- **Ours: record the cause, make the effect on the PC.** Nothing of the
  sound is recorded where it can be made again:
  - **A game's sound costs 0 bytes:** the engine's own demo (os-0012:
    3.97 KB/s, no frame cost seen) already holds every event that makes
    a sound; the same engine built for the PC (LegacySync) plays it and
    mixes it, the sound landing under the frames it belongs to (the play
    clock is the frames' 1/30 s, `snd_shots`).
  - **An OS chime costs 3 bytes** (`event::SOUND`: tone, level), made
    again by the same `rp_audio::chime` code at its time. The OS makes no
    other sound today.
  - **The game's frame counter costs 0 bytes:** the demo writes one
    player-input record a frame, stamped (the engine's `dem_usercmd`), so
    the replay's counter counts the X51v's records by their stamps, not
    the PC's frames: rec-20261208-155835's 5-second windows from the demo
    21.6, 22.6, 24.8, 35.2, 20.2 against the X51v's own log 21.5, 22.5,
    25.3, 34.3, 20.5. A counter of the PC's speed would read a flat 30.
- **Why ours wins:** the X51v spends about 4 KB/s and no measured frame
  time where the usual way would spend the card's bandwidth or the CPU;
  the video's sound is the engine's own full-quality mix, not a lossy
  encode of it; the counter says what the X51v did.
- **What it can't do, and its answer:** a sound not made from recorded
  causes (a legacy program's own PCM, R625) must be recorded as samples:
  measured first, compressed (ADPCM 4:1 is a few % of the CPU), only
  while that program plays. A demo that drifts (R620's light slices)
  changes pixels by a step, never the sound's timing.

## One recorder for every program, never changed per game (2026-12-08)

The recorder records at the layers every program has to go through, and
LegacySync replays those layers: a new game, port or Windows Mobile
program is recorded with no change to either. A per-game shortcut (an
engine's demo) is used when a program offers one, never needed.

- **What others do (a finding):** the final screen and the mixed sound,
  encoded live in hardware (Game Bar, ShadowPlay, Android); or a graphics
  API trace (apitrace, RenderDoc, GFXReconstruct) replayed on the same API.
- **Measured here first (rule 0, 2026-12-08, `LEGACYSYNC_STREAMSTAT`, the
  1,911 frames of rec-20261208-155835):** Half-Life recorded at the
  2700G driver (its jobs, screen-space) is 82 KB a frame, 39 KB LZ4'd,
  about 1.1 MB/s at the X51v's 28 fps: two thirds of the card's 1.7 MB/s.
  Against the last frame it is worse (44 KB: every corner moves when the
  view turns). Its new texture pages by hash are about 3 KB a frame. So 3D
  is never recorded after its transform; the layers chosen are the ones
  before it:

| Program | Pictures | Sound | Per-program work |
| --- | --- | --- | --- |
| Our apps and shell | the compositor's command lists (built) | chimes as events (built); a future app's sound at the mixer | none |
| Our game ports (any) | the port layer's inputs replayed: every key, touch, clock read and random seed through `rp_port`, the files read named by their path and hash; the port's PC build plays them (the virtual clock made two plays identical, R620) | made again by the replay (0 bytes) | its PC build, made by the port template; the engine's demo used where it has one |
| Windows Mobile apps (GDI) | the GDI calls as our command lists | the mixer's inputs | none: the compatibility layer records |
| Windows Mobile 2D games (GAPI, DirectDraw) | the screen buffer's changed tiles, compressed | the mixer's inputs | none |
| Windows Mobile 3D games (Direct3D Mobile, OpenGL ES) | the API calls before their transform (matrices, draws), each buffer and texture once by its hash, replayed through the same API on the PC (our own 2700G model drawing it) | the mixer's inputs | none |

- **The mixer's inputs** (every sound on the device passes our mixer): a
  sound played from a file recorded as the file (path and hash) and its
  time, a few bytes; a program's own generated samples as IMA ADPCM (4:1,
  a few % of the CPU), only while that program makes them. LegacySync
  mixes them again as the device did.
- **Why ours wins:** each program costs the X51v a few KB/s where the
  usual way would cost the card's bandwidth or the CPU; nothing is
  encoded lossily on the device; and the PC makes the pictures and sound at
  full quality from the causes. The recorder app has one job, writing the
  layers' records, and never learns about a game.
- **Its limit, and the answer:** a replay drifts if something the program
  read isn't recorded (a network answer, a hardware value): the layers
  record those reads too, and LegacySync says so in the video's log if a
  replay leaves the recorded path rather than guessing.

### An old program's tape (2026-12-28, R1351, Claude's call)

- **To the card** (`sys/tape/reel.rs`, `rp_today::rec::tape_claimed`): the
  shell claims a file beside the recording, `Recordings/rec-….rpop`, up to
  64 MiB, before the program starts; the kernel lets the program write
  there and never read (`TAPE_WRITE`), so what the card held before stays
  hidden. Whole 16 KB pieces go out with no table of the card touched, the
  length every eighth piece, and the shell cuts the file to its length after
  the game. A full card ends the recording, never the game. A program that
  falls over leaves all but its last 144 KB at most. **Not kept yet:** a
  battery out during the game leaves the file at its full claimed size, its
  length inside it right.
- **On the X51v** (`personality/ce/host/src/sys/tape.rs`; switched on by a
  recording that is running as the program starts): every library call of an old program goes
  through one door, so the tape wraps the machine behind it. A 3D call is
  kept as its number and the bytes it *read* from the program's memory
  (arguments, corners, texels); a stretch of 64 bytes or more read before is
  its number, two or three bytes. A 2D picture is kept in 16 x 16 squares,
  only those whose sums changed. Sound is the samples given to each stream.
- **On the PC** (`sys/tape/play.rs`): the same functions run again, their
  reads answered from the tape, and give the frame words and texels the
  2700G got. No call has code of its own in the recorder or the player, and
  a call that reads anything else than it did on the X51v stops the replay
  there and says where.
- **In the video** (`pc/legacysync/src/oldgame.rs`): the X51v's own 3D code
  (`rp_ce_load::solid`) feeds the words to our 2700G model, many copies at
  once, since a frame needs only its words and its textures: 298 frames of
  one textured square in 1.4 s on the PC (16.1 s one at a time, the same
  last picture). The sound is mixed at the times it was given. The model
  takes no fixed-point corners yet (R608), so they are made floats for it
  (`as_floats`), which the X51v draws the same (run port-runner-0002).
- **Still to do:** a real game's recording made and played; its bytes a
  second and its cost a frame measured on the X51v; the sound packed 4:1.

### R624's build: the tape (2026-12-08, Claude's call)

- **On the X51v:** `rp_port::tape::Taped` wraps the runner's `Sys` (the one
  interface every port reaches the device through) when the OS's hand-over
  says a recording runs (`-rpdemo <name>`), and writes `rp-xash/<name>.rpin`:
  the command line first, then each answer that decides the play (the
  clock as its step from the last read, each poll, the sound's room, take
  and play position) and each file and screen call's result. Streamed
  through the file layer beside the demo (`Files::stream` takes two files
  now, `.dem` and `.rpin`); written by the device's own `write`, never
  taped; closed and said in the run log at the program's end
  (`tape: R624: N records, B bytes, kept`). A full card stops the tape,
  never the game. Memory and modules are not taped (the PC answers them
  the same).
- **On the PC:** LegacySync finds `<name>.rpin` beside the recording (or
  on the card), runs the game with the words on the tape and answers the
  clock, the polls and the sound from it, each kind in its own order (the
  PC's C library reaches the files by another path than the device's:
  `chdir` asks `stat`, `dup` is answered in the face, so the files are the
  card's and only what decides the play comes off the tape). Each frame
  drawn is stamped with the device's time and the video takes the last
  frame drawn by each 1/30 s: the game at the X51v's own pace, slow frames
  included, its counter and its light the device's. When the tape ends the
  game is asked to end (`SYS_QUIT`, as Power held). A play that leaves its
  tape early is said in LegacySync's log.
- **The guard tests:** `tape.rs` (a replay answers every call as the
  device did; a program that leaves the tape stops at the call that
  differs; a full tape leaves the program untouched; the file written
  through the device's own writes; the command line first; damaged tapes
  read safely), `files.rs` (a demo and its tape streamed side by side on
  every card kind), `emu-game --xash --rec` (one whole tape on the card,
  its command line with `-rpdemo`, read to its end).

## Legacy Windows Mobile programs (2026-12-06)

Old programs reach the screen three ways (apps-and-packs.md section 4);
the recorder takes each its own way and names the way in the file:

- **GDI programs** (Pocket Word, most WM apps): our compatibility layer
  is the GDI, so its calls become the service's command lists and record
  as ours do. Windows itself recorded GDI calls the same way (the enhanced
  metafile).
- **GAPI games** write pixels into a screen buffer themselves. In our
  design that buffer is in the X51v's own RAM (fast to read, unlike the
  2700G's ~12 MB/s) and the 2700G scales it; most such games were 240 x
  320, a quarter of the panel. The recorder keeps only each frame's
  changed tiles against the last, compressed; cheap for card and puzzle
  games, to be measured for scrolling games where every pixel moves.
- **Anything, exactly: the whole device replayed.** The X51v records
  every input the system takes (presses, touches, clock reads, random
  numbers, what files and the network returned), and the PC re-runs the
  OS and the program in the emulator from them, frame for frame. The
  limits: anything not recorded makes it drift, and the emulator must
  model the 2700G enough for that program (2D well today, the 3D core
  partly).

## The fallback

Anything else (a playing video, a path none of the above covers): only
the rectangles that changed, read back by DMA at a low, capped rate and
compressed, said so in the file. Never the default.

## What it builds on

- The input trail (`shell/today/src/trail.rs`) and `cargo xtask
  emu-today-watch`, which already replays a device run's taps on the image
  in the emulator and saves the screen every second: the input-only form
  of this idea, and its first test bed.
- `rp_mbx_render`'s model and the 3D core's, the renderers the replay
  needs, already held to the device by the emulator checks.

## Built and measured (2026-12-06)

**The recording** (`services/capture`, `rp-capture`, no_std, the same
code on the X51v and the PC): a file of records; fonts, images, panel
art and pictures defined once, the first time a frame uses them, by
their whole content (a recording needs nothing of the build but its
renderers); each frame its draw list as bytes, squeezed by a small LZ77
against the last frame's list (`lz.rs`: LZ4's shape, a 4096-entry hash,
the last list as its dictionary, so a command that moved still repeats);
a frame drawn the same as the last is not recorded. Events for what is
not in a frame: the wallpaper, the look, the windows' backdrop.

**Rule 0 on the delta:** a delta that compares command *i* with command
*i* breaks at the first inserted command (a row added to a list shifts
every command after it); the dictionary finds a repeat wherever it
moved, like zstd's dictionaries and VNC ZRLE's kept stream. Measured on
the tour below: 176 bytes a recorded frame for 2-6 KB lists.

**`cargo xtask capture-check`** drives the shell through a tour (Today,
the Weather app's four pages and a scroll, Calendar, the shade by the
D-pad, the look changed and back) at 30 frames a second as the image
draws them, records it, plays the recording alone into a fresh renderer
(LegacySync's own replay) and compares every screen: **all 55 different
screens pixel-exact.** Measured:

| | Bytes | |
|---|---|---|
| Frames (75 recorded of 137 drawn, 62 the same as the last) | 13,223 | 176 B a recorded frame, 97 B a drawn one, **2.9 KB/s** |
| Definitions (once: 4 fonts 60 KB, 12 pictures 227 KB, images, art) | 306,757 | |
| Events (the wallpaper 460 KB, the look, the backdrop) | 460,844 | |

2.9 KB/s is 0.2% of the card's measured 1.7 MB/s write speed. The one-time
part is the next to cut (R557). **Measured on the 251 s recording of
2026-12-08 (2.43 MB):** frames 112 KB (5%); pictures' data 1.05 MB, the
carousel's faces 822 KB, the wallpaper 208 KB (sent 7 times), fonts 190
KB. **Cut first (2026-12-09):** after a game (`lent_back`) every picture
was defined again, 15 of them the same words under the same key (about 14%
of that file); each picture's words are now hashed when defined and
checked when next used after a game, sent again only if they changed.
**Weighed and not built:** a store on the PC by hash (the X51v sending a
definition's hash alone when the PC holds it) would cut about 60% of that
file, but a recording would no longer play on its own: on another PC, or
with the store lost, its fonts and pictures would be missing. 2.4 MB for
four minutes costs nothing on the card or the dock, so every recording
stays whole.

**LegacySync's job** (`pc/legacysync/src/capture`, `legacysync capture
<file>`): the recording replayed through the 2D engine's model and the
image's own set-up code (`rp_today`), then a Motion-JPEG `.avi` at 30 fps
(`jpeg.rs`, `avi.rs`; Windows' own players open it). The JPEG encoder
counts each frame's symbols and writes its own Huffman tables (Annex K.2,
as `cjpeg -optimize`) instead of the 1992 photographic examples. The
tour's 4.5 s made a 7.9 MB video at quality 85 in 0.6 s. **MP4 (R557 (2),
2026-12-09):** an `--out` ending `.mp4` makes H.264 (High profile, 4
Mbit/s) and AAC by Windows' own Media Foundation sink writer (`mp4.rs`:
the DLLs loaded when asked, nothing linked or installed; the GPU's
encoder when it takes system-memory frames, else Windows' own). The
colour is converted here (BT.601's limited range, what players assume for
a screen this size); a held screen is one sample of the held length;
sound at a rate the AAC encoder lacks (it takes 44.1 and 48 kHz) is
resampled to 48 kHz by a windowed sinc. The 251 s recording of
2026-12-08: 12.0 MB against the `.avi`'s 50.2 MB, made in 12.4 s against
15.2 s, its frames 39 dB from the `.avi`'s (the menus' text alike at 2x).

 (2026-12-06)

**How others do it (surveyed first).** iOS: a key in Control Center, a
3-2-1 count on it, the clock in the status bar turned into a red pill;
a tap on the pill asks "Stop recording?"; saved to Photos with a banner.
Android 11 and later: a Quick Settings tile opens a sheet (sound: none,
media, mic or both; show touches), Start, a 3-2-1 count, then a red chip
and a notification with Stop. Windows' Game Bar: Win+Alt+R, a small
floating timer with a stop key, "Game clip recorded". macOS: Shift+Cmd+5's
toolbar, a stop key in the menu bar. Windows Mobile 5 had none.

**Why theirs count down.** A pixel recorder films whatever is on the
screen, so the count gives a moment for Control Center or the sheet to
close, and the first seconds of every video still show it closing and the
red pill sitting in the corner. **Ours records the draw lists,** so the
shade and the recorder's own marks are simply left out of the recording:

1. **Start.** The shade (a tap on the status bar) holds one new key under
   the look switch: RECORD SCREEN (`rec1-shade-record`). A tap starts it
   and closes the shade; the video's first frame is the screen under the
   shade. No count, no options sheet: the touches and the sound are
   chosen when LegacySync makes the video (show the taps or not, the
   sound or not, the size), since the recording keeps the input trail and
   the mixer's events either way.
2. **While it runs.** A red dot in the status bar, left of the battery:
   with the time so far (A, `rec2a-bar-dot-time`): **the pick,
   2026-12-06** (B, the dot alone, `rec2b-bar-dot`, was not picked; its
   pictures stay in `docs/design/mockups/recorder/`). Not in the video.
3. **Stop.** A tap on the bar opens the shade with STOP RECORDING in the
   key's place, the time and size so far beside it
   (`rec3-shade-stop`). The recording ends at the frame before the shade
   opened, so its end is clean too.
4. **Saved.** The reminder banner's card (look A): SCREEN RECORDING
   SAVED, its length and size, that LegacySync makes the video when
   docked; DELETE and OK (`rec4-saved`). Nothing leaves the card without
   the user.
5. **Docked.** LegacySync finds the recording, makes the MP4 in the
   PC's Videos folder and says so.

**D-pad and stylus (the HARD rule).** Every step works by both. The
D-pad's way into the shade: the status bar becomes a focus stop after
Start, Enter opens the shade (built 2026-12-06, R555: before it the
shade had no D-pad way in, a gap in R448). In the shade, Down from the switch
reaches the key (drawn focused in `rec1`), Enter presses it. The banner's
keys take Left/Right and Enter as the reminder banner's do. **No new
button job:** the Record button stays Windows Mobile's voice recorder.

**Why ours wins:** one tap to start and one to stop, as iOS, but no count
to wait through and nothing of the recorder in the video; and the choices
others ask before the start (sound, touches) are made afterward, when
they can be seen, and changed again without recording again.

Drawn with the shell's own code (`shell/core/src/recorder.rs`, the
previews' `LOOK_REC*` options; nothing in a device image), both looks:
`docs/design/mockups/recorder/` and its `recorder-sheet.jpg`.

## On the X51v (built 2026-12-06)

**What is recorded, and where it is cut.** The image (`rp-today`) records
at the compositor's door, not in the renderer: each frame it hands the
compositor (after it is drawn, so a refused frame is not recorded), and
what the compositor does outside a frame, as events:

| Event | When the image... | The replay (LegacySync) |
|---|---|---|
| `KEEP` | keeps the screen for a return (Today left) | the 2D renderer's own `keep_shown` |
| `SEED` | starts a frame from the kept screen | its own `seed` (whole if refused) |
| `KEPT_NEXT` + a frame | composes Today ahead into the kept screen | draws it held (the graphics service holds every frame), copies it out as the compositor's landing does |
| `PAGE_BAND` + a frame | draws a Weather page's band on the CPU (`build_page`) | the same CPU renderer, then 32 bits or ARGB4444 dithered, as the image |
| `LAYER` | shows, moves or takes down the page layer | the page blended over the screen in its window by its alpha, rounded as the emulator's display model mixes planes (`intel-2700g.c`); the app's own frame held aside (an opening's last step) adds nothing: the replay drew it on screen |
| `SCENE` | opens or closes the 3D area (the carousel) | the area's 3D drawing made again from `RING`'s frames over the faces (R576) |
| `CARDS` | nothing (the task switcher's frame, R479) | its quads as set, over the open apps' pictures (`FACE` from 32 on), on the 3D core's model |
| `FADE` | starts the look's 250 ms cross-fade (`Graphics::fade_begin`: the old screen on the video plane over the new look's frame) | the screen shown held over the next frame, then mixed over it once a refresh (60 a second) along the display's own curve (`rp_graphics::alpha_at`) and rounding, the new frame alone at 250 ms; a newer screen ends it at once, as on the X51v (R557, 2026-12-09) |
| `LOOK`, `BACKDROP`, `WALLPAPER` | as before | as before |
| `RADIO` | takes a station's bytes to play them (512 bytes an event) | the station's sound, decoded from its own bytes at the place `MUSIC` names |
| `FILM` | the film in Videos opens, plays, pauses, is sought, moves (the full screen, its bar) or closes: its state, its place on the panel and in time, its file's size and path | the same file played into its place under what the page draws there, and its sound into the track |
| `CURSOR` | the mouse's pointer moves (16 ms apart at most), comes, fades or goes: its place and how solid it is, 6 bytes | the OS's own pointer drawn there over each frame of the video (it is on a chip plane no recorded frame holds) |
| `MAP` | a map with the radar on it is shown: the place's map file itself, once a recording for each place, in pieces of 8 KB, one a pass | the map under the radar, with no card at hand. An older recording's is read from the card, or this PC's kept copy |
| `DIAL` | the contrast dial moved off its default, or back: its step and curve, 2 bytes | the wallpaper and the glass panels' art made through the same curve (R1244: both were at the default); an older recording has none and draws at the default |

**A film in the video (R1243).** A phone's recorder films the finished
pixels, so a film is in them, and is encoded a second time. The X51v's
film is on a plane of its own that no recorded frame holds. Copying it
would cost the film its own frames. So a recording says only what the film
did (`FILM`, 18 bytes and a path at each change:
`services/capture/src/film.rs`), and LegacySync plays the same file into the
video (`pc/legacysync/src/capture/film.rs`):

- **Under what the OS drew.** The page is replayed twice, its film window
  black, then white. The difference at each pixel is how much of the film
  shows through it. The volume, the Start menu, a shade and a letter's edge come
  out right with no rule of theirs known here, and stay right as they
  change. The X51v itself hides the film while the volume or a menu of the
  shell's is over it; the video shows it on under them, as asked for.
- **In step.** Each video frame shows the film's picture due at that
  moment on the film's own clock; the sound is cut from the same file at
  the same place. A film that stood still for want of time on the X51v (a
  picture over 0.25 s behind its sound) stands in the video too; shorter
  lags don't show there. The full screen and its bar are no cut in either.
- **The full screen** is the turned film and its bar, drawn by the Videos
  app's own code from the film's name, time and length. Not in the video:
  the ring round a key the D-pad is on, and the bar's short show of the
  sound's level.
- **The file** is this PC's own if name and size match, else the card's in
  drive mode or a reader, copied and compared byte for byte. The card's
  reader on the X51v gives a letter that isn't ASCII as `?`: such a name
  is matched letter by letter, and by size. Copies are
  kept 30 days after their last use. The dock's link carries no files from
  the card yet, so a film that is only on the card needs drive mode once.
  Every card on the PC is looked at, the SD Card and the CF card alike.
- **Missing films** (and maps): the rest of the video is made, and the
  Videos page names every one it waits for and the card it is on. When a
  card comes to the PC the video is made again by itself, each film tried
  once a card: no Remake to press.
- **Read by** FFmpeg where the PC has it, else by Windows' own reader.
  Neither is shipped with LegacySync.

`cargo xtask capture-film` records the real Videos page with a made-up
film and makes its video; the film flashes and sounds at each second, so
picture and sound can be measured against each other.

**A station's sound (2026-12-24).** A phone encodes the sound it plays a
second time; the X51v copies the station's own compressed bytes as the
player takes them (`radio_took`), about 1 MB a minute at 128K, with
nothing encoded and nothing lost. So:

- **Recording needs no LegacySync near and no dock.** On Wi-Fi or docked,
  the recording is one file that holds the picture and the station.
- **LegacySync makes the video** (as for every recording): it is the one
  place that turns a recording into an MP4. It needs the file only.
- Spotify through LegacySync's link is the exception: LegacySync keeps
  that sound itself as it sends it, so its video is made on that PC.
- A recording begun with a station already playing is silent for the
  sound already in the X51v's hand (a second or two), then has it. An Ogg
  station begun that way stays silent: its headers came before.

**Pictures never hold the screen (today-0271, 2026-12-24).** Frames that
use the renderer's layers (an app closing) sent every picture they named
at once: 2.5 MB squeezed in one frame, the screen still for 2.9 and 2.4 s.
They now send a share as every frame does, are never dropped, and the rest
goes 4 ms at a time while nothing moves, or a piece each 100 ms while
something does (`Recorder::catch_up`). A moving frame's own share is 8 KB
squeezed (it was 16, about 18 ms). The replay reads ahead for them. SAVED's log line
says the most any one call took.

A recording starts with no kept screen and no page the replay has seen:
the image draws every page again into it (their keys marked stale) and
starts no frame from a screen kept before it. The shade is never
recorded, and the bar's mark (dot and time) is left out by its commands'
place in the frame (`Shell::rec_hidden`).

**Rule 0 on the card writes.** Android and iOS append an MP4 through the
file system's cache, cluster by cluster; on FAT every append rewrites the
FAT and the directory entry. Ours reserves one free run at the start
(`rp_fat` stage, 64 MiB tried first, down to 1 MiB), writes whole sectors
straight into it from a 256 KiB RAM ring while the screen is still (or the
ring half full), and at the stop links the run with its real length
(`Staged::shorten`, new in `rp-fat`, then the commit): a reset part way
leaves nothing allocated and no half file. The files are
`Recordings/Screen Recording 2026-12-06 140533.rpcap` (Windows 11's own
recordings' pattern, so they sort beside them).

**RAM.** The recorder's working room (~33 KB: two frame bodies, the
squeezer's table and output, the pictures defined) and the ring
(256 KiB) come from the shell's RAM pool, made once at the start and
untouched while nothing is recorded: none of the image's own RAM. The
recorder itself (its tables of what it defined) is ~600 bytes.

**Not yet recorded (R557):** the 3D core's composed lists, which the
replay draws by the 2D engine (a step of RGB565 apart under glass at most,
as emu-apps allows). The carousel's drawing is recorded since R576, the
look's cross-fade since 2026-12-09 (`FADE` above).

**An app opening in depth replays as the display mixes it (2026-12-09).**
Nothing new is recorded: its frames already carry `LayerOp::Depth`, and the
replay's renderer puts the leaving screen on the video plane as the X51v's
does. The replay reads that picture from the plane's address (`VSCADR`)
and mixes the arriving screen over it with both planes' alphas
(`rp_draw::depth::alpha` and `dim`, over black), at every refresh between
the frames from the first frame shown, as the renderer's `depth_tick` writes
them; its clock is the recording's, since the replay renderer's own count
is not time. Test `an_opening_in_depth_replays_as_the_planes_mix_it`.

**Proved in the emulator (`cargo xtask emu-rec`, 2026-12-06).** The tour
records Today, Weather's three pages on the layer, the Start menu and
Calendar for 28.3 s: 802,753 bytes on the card (188 frames recorded, 18
the same skipped; 318,568 bytes of them the one-time definitions, so
about 17 KB a second after them), and every one of the eight screens the
emulator showed at rest is one the replay makes, pixel for pixel below the
title bar. On the way it found three replay faults, each fixed in the
replay rather than the image: the kept compose shown instead of held, the
aside frame drawn as a grey glass, and the layer mixed without the
display's rounding (off by one in 123,054 pixels; xtask's own planes
model in `emu/today.rs` had the same and was fixed with it). The image
logs its own cost at each stop (`recorder: saved ... CPU N us a frame
recording, M ms writing the card in all`): the emulator's times are not
the X51v's (the emulator's run: 285 us a frame, 3 ms of card writes in
all), so the device run measures them (R554).

## Open

- Decided: the bar's mark is A, the dot and the time so far
  (2026-12-06).
- Privacy: a recording holds everything typed or shown; it is kept on the
  card only, named as such, never sent anywhere without the user.
- Measure first (rule 0): the bytes a frame and the CPU cost on a real
  session, the replay identical to the device's screendumps.
