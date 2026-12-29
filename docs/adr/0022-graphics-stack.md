# ADR-0022: The graphics stack: compositor, GDI layer and the MBX renderer

- **Status:** Accepted (2026-10-14, by the project owner; drafted
  2026-10-13; open questions 1-4, 6 and 7 answered below, 5 is a
  measurement). **Point 3 amended 2026-10-19** (option D of
  docs/design/ui.md, voted and the text signed off by hand).
- **Date:** 2026-10-13

## Context

What exists (all measured on the X51v unless marked):

- **The shell's path today (ADR-0021):** `rp-shell` emits a `Frame` (a
  command list plus dirty rectangles); `CpuRenderer` (`rp-gfx`) draws it
  into an ARGB8888 layer in SDRAM (1.2 MiB) and flushes the dirty
  rectangles, dithered to ARGB4444, into the graphics plane in 2700G
  memory. Touch-to-flush: median 30 ms, worst 71 ms (`rp-today`, 107
  touches); redraws stall input sampling.
- **Scan-out composition works (rp-blend, 2026-10-12):** the wallpaper
  sits in the video plane (YUV 4:2:0), the interface in the graphics plane
  with per-pixel alpha, mixed by the display controller at no CPU or
  memory cost per frame.
- **2700G memory is slow for the CPU:** writes 32-41 MB/s even
  write-combined; a full 16-bit screen takes 14.5 ms to write; reading it
  is ~4x slower again (61 ms for a pattern fill that read it).
- **The MBX 2D engine (item 69, 2026-10-13, docs/hw/2700g.md):** fed
  through a 4 KiB command window; solid fills **3.1 ms** per full screen
  (CPU 14.5 ms), 20 fills queued in 36 µs, the CPU free meanwhile; WM's
  own fills 3.2 ms. Copies, colour-keyed copies, clipping, format
  conversion, scaling, rotation, palettes, 1 bpp masks and solid colour
  through a 4 bpp coverage map (anti-aliased text) exist in Dell's
  driver; copies pass in the emulator, the device run is pending.
- **What the 2D engine can't do (A: Dell's driver never does it, and pays
  to work around it):** read system RAM (every address is masked to its
  own memory; the driver copies bitmaps into four staging slots in local
  memory with the CPU, then blits, waiting on a fence per band);
  per-pixel ARGB blending onto the destination; gradients.
- **The MBX 3D core** answers at `0x0FFE4000` (ID read on the device);
  its tile/region and object formats are partly known (docs/hw/2700g.md:
  per-vertex colours, textured objects with blend words, Dreamcast
  PowerVR2 lineage). Its render-target registers are set by a client
  library outside Dell's display driver and are unknown. Not brought up.
- **Plans already written:** DESIGN.md §7.1 (legacy GDI apps and GLES
  apps into one compositor, a backend trait with the MBX 3D core and a
  software rasteriser as the reference); ROADMAP: "compositor/UI and GDI
  designs written GPU-first, with the CPU as fallback", "2D blitter
  driver; GDI and compositor accelerated"; DESIGN.md §8: all three 2700G
  blocks (3D, 2D, video) are required; the software path is the test
  reference, not a shipping substitute.
- **ADR-0021 assumed** the MBX renderer would take the same command list
  with "nothing CPU-only" in it (gradients, alpha masks). The 2D engine
  alone can't honour that for gradients and ARGB alpha; the 3D core
  might.

**The goal (2026-10-13):** the GPU drives the screen, not only so the CPU
can rest and save battery but because it is faster and more responsive.
The likely hardware limit above (the 2D engine reads only its own memory)
does not block that; it decides where the screen's content has to live
(decision 2).

Constraints: 64 MB RAM and non-XIP flash (every SDRAM byte counts:
docs/memory-budget.md), 16 MiB of 2700G memory (about 15 MiB free with the
two planes in it), no FPU, touch answered within 50 ms (design brief),
looks win over RAM when a real trade-off remains (2026-10-12).

## Decision (proposed: every numbered part is for the vote)

1. **One stack, three layers.** Programs draw into **surfaces**; the
   **compositor** puts surfaces on the screen; a **renderer** executes
   drawing for a surface. Native programs (the shell first) draw with
   `Frame` command lists (ADR-0021); legacy WM programs draw with **GDI**
   calls, translated by a GDI layer into the same operations. Both meet
   the same renderer trait, so legacy support never constrains the
   native design (DESIGN.md §6).
2. **Surfaces live where their renderer can reach them.** Because the 2D
   engine reads only 2700G memory, a GPU-drawn surface lives in 2700G
   memory (RGB565 or ARGB4444, 600 KiB for a full screen); a CPU-drawn
   one lives in SDRAM and reaches the screen by a flush. The surface type
   says which; the compositor never reads 2700G memory with the CPU
   (docs/hw/2700g.md).
3. *(Replaced 2026-10-19 by the amendment below; kept for the record.)*
   **The compositor uses scan-out planes first, the 2D engine second, the
   CPU last.** Wallpaper and full-screen video: the video plane (zero
   copies). The interface: the graphics plane, per-pixel alpha over the
   video plane (measured). A full-screen program's surface becomes the
   graphics plane by pointing `GSCADR` at it (a flip, zero copies).
   Windows on the interface plane: 2D-engine copies from their surfaces,
   clipped, colour-keyed where they have a transparent colour. The CPU
   composes only what the engines can't (below).
4. **Renderers behind one trait, chosen per operation, not per frame:**
   - `CpuRenderer` (exists): the reference and the fallback for every
     operation; the emulator's golden images compare against it.
   - `Mbx2dRenderer` (next): fills, copies, keyed copies, clipping,
     anti-aliased text from a 4 bpp glyph atlas kept in 2700G memory,
     1 bpp masks; one command batch and **one fence per frame**.
   - `Mbx3dRenderer` (later, its own ADR): gradients (per-vertex colour),
     ARGB-blended images and glass, scaling and rotation, GLES.
   Operations the active GPU renderer can't do are drawn by the CPU into
   a small SDRAM tile and copied in (the open question below decides
   whether by CPU or DMA). ADR-0021's trait changes from "takes the whole
   frame" to "takes the whole frame and says which commands it took";
   the shell still doesn't change.
5. **The GDI layer is a translator with a software floor.** `PatBlt`,
   `BitBlt`/`StretchBlt` with the common ROPs, `TransparentBlt`,
   `ExtTextOut`, `FillRect`, `Polyline` (horizontal/vertical runs as
   fills) go to the 2D engine on device surfaces; DIB sections and other
   system-RAM bitmaps are staged into 2700G memory first; everything else
   (arbitrary ROP4, diagonal lines, `AlphaBlend` until the 3D core) runs
   on the CPU reference. Correctness first: every GDI call has a CPU
   implementation and a test, and the engine path must match it pixel
   for pixel in the emulator.
6. **Only the graphics service talks to the engines.** The command window
   and the MBX registers are mapped into the graphics service alone
   (ADR-0016 driver host). Programs hand it command lists or GDI calls;
   the service validates every rectangle, surface and address before it
   becomes an engine command, because the engine can write any byte of
   2700G memory, including other programs' surfaces and the planes.
7. **Completion without spinning:** the service queues a frame's
   commands plus one fence and sleeps; it learns the fence landed at the
   next vsync or timer tick (no 2D completion interrupt is known yet:
   open question 5), so no CPU time is spent polling.

## The four lenses

| Lens | Effect |
|---|---|
| 🔁 Iterate | Every renderer is checked against `CpuRenderer` pixel for pixel in `cargo xtask emu` (the fork models the 2D engine since rp-v0.12.0; an overlapping copy without its direction bit smears there as on the chip). Per-frame timings (queue, fence, flush) go to the run log, so each backend is measured, not assumed |
| ✨ Modernize | A compositor at all (WM drew straight onto the screen); per-pixel alpha interface over a video-plane wallpaper; anti-aliased text everywhere (WM's ClearType was optional); GPU access confined to one validating service |
| 🗄️ Legacy support | WM programs keep their GDI calls; the common ones run on the same 2D engine WM used, at WM's measured speed (fills 3.1 vs 3.2 ms), the rest on a tested CPU path |
| ⚡ Better / faster | Fills 4.7x faster than the CPU with the CPU free; surfaces in 2700G memory move the 1.2 MiB ARGB8888 layer (and window back-buffers) out of SDRAM; full-screen programs flip instead of copying |

## Hardware limit or choice?

| Behaviour | Limit or choice | Evidence |
|---|---|---|
| The 2D engine reads only 2700G memory | **Hardware for 2D copy addresses (measured 2026-10-14)**: 32 MiB decoded, its 16 MiB mirrored and a constant between; no copy address reaches system RAM. Other paths (3D core fetches, undecoded commands, bus mastering) **untested** | (P) docs/hw/2700g.md |
| A copy down over itself on the CPU (WM) | **Choice**: the engine does it in one command with a negative stride, 4.2 ms full screen, the CPU idle (measured); bit 23 is not the way | (P) docs/hw/2700g.md |
| The CPU reads 2700G memory slowly | Hardware (measured: 61 vs 14.5 ms) | docs/perf.md |
| No ARGB blending or gradients in the 2D engine | **Wrong (measured 2026-10-14, `rp-mbx-blend`):** with header bit 17 the 2D engine blends ARGB8888 and ARGB4444 sources per pixel, and 4 bpp coverage with a solid colour, with source and destination factors set by the blend word (docs/hw/2700g.md). Gradients: not as such, but a colour through a coverage ramp is a 16-step one. Decision 4's split (ARGB images and glass on the 3D core) is for the user to revisit | (P) |
| WM has no compositor: programs draw on the screen | Choice (2005 RAM and CPU budget) | WM's design; replaced here |
| WM stages bitmaps with the CPU, synchronously, four slots | Choice | (A); alternatives: DMA, surfaces born in 2700G memory |
| WM's interface is opaque RGB565 | Choice: the planes do per-pixel alpha (measured) | rp-blend |
| 16 MiB of 2700G memory | Hardware | docs/hw/2700g.md address map |

## Alternatives considered

1. **Keep ADR-0021's path for everything (compose in SDRAM, CPU flush),
   use the GPU only for fills and scrolling.** Cheapest, proven on the
   device. Rejected as the end state: every visible change still costs
   CPU writes at 32-41 MB/s (a full ARGB4444 flush is ~600 KiB of them),
   the 1.2 MiB layer stays in SDRAM, and legacy GDI programs get no
   acceleration where WM had it (fills 4.7x slower). Kept as the
   fallback renderer.
2. **Surfaces in 2700G memory, 2D engine only (WM's model plus a
   compositor).** Fast for what the engine does; glass, gradients and
   ARGB images fall back to the CPU, and the shell's look is mostly
   those. Proposed as the next step, not the last.
3. **The 3D core for everything now** (DESIGN.md §7.1's plan: textured
   quads, per-vertex colour gradients, blending). The most capable and
   the plan of record, but its render-target registers are unknown and
   the tile setup unproven: unbounded risk on the shell's critical path.
   Proposed as its own ADR once a first 3D triangle is measured.
4. **Keep SDRAM composition but flush with the PXA27x's DMA controller**
   (the CPU free during the copy). Unmeasured: depends on DMA write
   speed into CS3 versus the CPU's 32-41 MB/s. Not rejected: it is the
   answer to "CPU-only operations" in decision 4 if it wins, and open
   question 2 measures it.

## Consequences

- `rp-draw`'s `Renderer` trait gains; the shell doesn't change.
  `rp-gfx` keeps `CpuRenderer` as the reference.
- A graphics service owns 2700G memory: an allocator for surfaces, the
  glyph atlas and staging, with the planes at fixed places
  (docs/memory-budget.md to gain a 2700G memory table).
- New crates: the 2D command encoder (pure, host-tested: the words
  already in `rp-mbx`), `Mbx2dRenderer`, later the GDI layer and
  `Mbx3dRenderer`.
- ADR-0021's "nothing in the list is CPU-only" holds only once the 3D
  core is up; until then gradients and ARGB images are CPU work.

## The answers (2026-10-14)

- **Question 4, format:** mixed. The shell's glass layer stays ARGB4444
  with per-pixel alpha over the video-plane wallpaper; a full-screen
  program's surface is RGB565 and becomes the graphics plane by a flip.
- **Question 6, legacy GDI:** what WM accelerated (fills, copies,
  transparent copies, text, horizontal/vertical lines) on the 2D engine;
  everything else on the tested CPU path.
- **Question 7, the 3D core:** after `Mbx2dRenderer` draws the shell;
  then a time-boxed start (goal: one measured triangle) under its own ADR.
- **Downward overlaps are the service's job** (the request was that the
  fix be automatic and the most efficient that works): the graphics
  service sends a copy down over itself as one copy with a negative
  stride (measured fastest, no CPU work); bottom-first strips are the
  fallback. Scrolling content can avoid the copy altogether by moving the
  surface's start address. Nothing above the service sees it.
- Question 5 (a completion interrupt), measured 2026-10-14
  (docs/hw/2700g.md): **no 2D completion signal exists in the MBX status
  register under any enable**, and no 2700G interrupt reached a PXA pin in
  four runs (Dell's driver polls its fences too). Decision 7 therefore
  wakes by a timer set from the measured engine speeds (fill 3.1 ms, copy
  4.8 ms per full screen) and reads the fence once; flips are timed from
  the scan-line counter `DVLNUM`. Left open: SYSINTR 27's pin (in the
  unextracted OAL). The user accepted the decision on 2026-10-14, with the
  rule that the hardware is the only limit: WM's and Dell's ways are
  findings to beat, never a ceiling or a fallback.

## Amendment to point 3 (accepted 2026-10-19, signed off by hand)

The pick was option D of docs/design/ui.md after `rp-gpubench` measured
the 3D core (docs/hw/2700g.md "Texture shapes", 2026-10-19). The user
signed this text off the same day (after a review that added the pan's
bad case, bounded and unbounded content, the emulator, the upload as a
static cost and C20): it replaces point 3.

**In plain words.** Each way of putting pixels on the screen does what
it is measured best at. When the whole screen moves (a page swipe, a
flick through a list, a screen sliding in), the display is pointed at a
different picture, or a different place in a taller one: nothing is
redrawn, at the panel's full 60 frames a second. When part of the screen
changes (a sheet sliding up, a dimmed backdrop, glass, a fade, moving
clouds, the carousel's panels), the 3D core redraws only the tiles that
changed, under a frame budget so a frame never runs late. The 2D engine
keeps the copies and fills it already does; the CPU draws text and what
the engines can't.

**Point 3, amended:** *The compositor moves whole screens with the
scan-out planes, composes partial changes with the 3D core, copies and
fills with the 2D engine, and draws on the CPU last.*
- **Planes:** the wallpaper and full-screen video on the video plane;
  the interface on the graphics plane; whole-screen moves by changing
  where a plane reads (`GSCADR`), written in the blanking at the frame
  event (VEVENT0, line 643: a write takes effect at once, measured).
  **Bounded and unbounded content:** content that fits a picture of a
  fixed, budgeted height (a few screens: a launcher's pages, a settings
  screen) is drawn once into it and panned by repointing alone. Content
  taller than that (a long list, a long web page) never gets a taller
  picture: the picture is a window of fixed height over the content,
  the rows coming into view are drawn into it ahead of the pan (a
  480 x 48 16-bit strip 1.4 ms in row order, measured), and when the pan nears
  the window's end the window is re-based by one 2D-engine copy (a 16-bit full
  screen 4.2-4.8 ms, measured) and the repointing continues. The window's
  height and the look-ahead are set by the fastest flick the shell
  allows, so a long list can't find a gap at run time.
- **The 3D core:** layers are textures (a 480 x 640 layer in one
  512 x 1024 texture); a frame renders only the changed tiles; the frame
  budget comes from the measured per-tile costs (bare ~5.3 us, textured
  ~11.3 us, each translucent layer ~8 us more, at today's clock), and an
  animation that would overrun gets fewer layers or a smaller area, never
  a late frame. One screen redrawn in bands behind the scan line, or two
  screens flipped at the frame event (both measured smooth), by what the
  frame needs. **The budget is the measured cost table above, not the
  renderer's own estimate** (`predict_us`, which quality audit C20 found
  far under full-tile costs): C20's open status doesn't hold the budget
  up, but C20 is still fixed wherever the estimate is used (the
  renderer's poll timing, any scheduler that reads it).
- **The pathological case, a translucent layer over a pan:** a
  full-screen translucent layer (glass, a dim) over content that pans
  changes every tile every frame, which is the full-screen 3D cost again
  (~20 ms a layer) and can't fit a frame. Chosen behavior, in order
  (refined 2026-10-19, approval):
  1. **Scan-out blending first:** the panning content goes on the video plane and
     pans by repointing it; the translucent layer stays on the graphics plane
     with per-pixel alpha, and the display blends the two during scan-out
     (measured, point 3 as first accepted) every frame at no render cost. The
     glass stays glass for the whole pan. One translucent layer this way (the
     display has one blend stage between the two planes). **Rests on one
     unmeasured fact:** that a video-plane repoint (`VSCADR`) takes effect as
     `GSCADR`'s does (queued: docs/hw/2700g.md "Queued device test: the video
     plane's repoint"). **Caveat found writing that test:** the video plane's
     known formats are all YUV (4:2:0 and four 4:2:2 orders), so content panned
     on it is stored as YUV: full sharpness for brightness, half for colour
     (coloured text and thin coloured lines soften), and the CPU converts what it
     draws (the 3D core can't draw YUV). The same run measures the planes swapped
     (the RGB content panned on the graphics plane, the video plane above it as
     an even tint at one global alpha: dims and even glass at full quality), and
     run D probes the video plane's unnamed format codes for an RGB one. Which
     arrangement serves which layer is settled by those results, with the user.
     **Run C on the device (2026-10-19, twice):** the video plane's repoint takes
     effect at once (as the graphics plane's); a YUV pan under per-pixel glass
     and an RGB pan under a video-plane tint were both smooth, and the YUV text
     looked nearly the same, perhaps slightly soft, in motion. Run D is still to
     run. **Run D (2026-10-19, the photos):** the caveat is lifted: the video
     plane takes the graphics plane's RGB formats (`VSCTRL` 7 showed an RGB565
     card exactly; 4, 5, 6 and 8 read as ARGB4444, ARGB1555, RGB888 and
     ARGB8888), so content panned on it is RGB, at full quality and with no
     conversion.
  2. **Fallback, dropping the translucency:** for a second translucent
     layer, or if the video plane's repoint doesn't behave, the layer's
     translucency is dropped for the pan's duration (shown as an opaque
     tint of its colour, or hidden if it is purely decorative) and
     restored with one render when the pan stops.
  3. **A layer that moves with the content** is frozen into the panned
     picture (drawn into it once) so it pans with it at no cost.

  A designed behavior, not whatever the budget happens to cut.
- **The 2D engine:** copies (negative-stride scrolls), fills, keyed
  copies, glyph runs, as accepted.
- **The CPU:** text and what no engine draws, uploaded by DMA where the
  CPU has other work. **A layer's upload is a static cost, not a per-frame
  one:** reordering a full layer for the 3D core in SDRAM (37 ms) and
  copying it by DMA (34 ms, the CPU 79% free) is ~71 ms, four frames, paid
  once when the layer's content changes. Consequence: **a CPU-drawn
  full-screen layer can't animate its content at 60 frames a second**;
  only its position, transform and alpha animate (the 3D core), and its
  content changes in strips (a 480 x 48 strip 3.0 ms in texture order).
- **The emulator:** the pan path isn't called done until the fork models
  a `GSCADR` write taking effect at once, mid-frame, as measured
  (docs/hw/emulator.md lists it to model), with an emulator check that
  fails without it; the same holds for rectangular textures before the
  compositor relies on them.

**Pluses:** the SPB look smooth at today's clock (whole-screen motion
costs no render; partial effects fit the budget); the CPU free most of
each frame; memory per full-screen layer 1 MiB (16-bit). **Minuses:** two
tools inside one compositor to keep in step (one service owns both, so
nothing above it sees the difference); full-screen 3D effects (a whole
screen turning in 3D) run at ~35 frames a second or are shaped as moving
panels instead. **Hardware limit or choice:** the full-screen cost is the
3D core's at 49.8 MHz (a hardware limit at today's clock; a faster clock
is the open lever). **Four lenses:** iterate (each tool replaceable
behind the compositor), modernize (a layer compositor as phones use),
legacy (old programs' windows are layers like any other), better/faster
(nothing redrawn to move). **Security:** no change: one service owns the
GPU (ADR-0030), layers stay inside its memory quotas.

## Amendment: a hidden screen composed in strips (accepted 2026-12-26: the tracking session's yes the coordinator's six conditions in it)

**What is so today.** `Graphics::compose_kept` draws a screen nobody is
shown whole into the kept picture, as one job: the caller spins until it
lands. Used for the ring's faces (a page drawn behind Today). On the X51v
that is part of a pass of 76 to 120 ms (kit 20's log, seven faces; 27 to
31 ms of it, the face's taking, is a pass of its own since 6d0fb75b7), so
50 to 90 ms remain in one stop.

**What others do.** Android and iOS draw hidden screens on another thread
or process and another core. The X51v has one core and one 2D engine: a
thread would take the time from the frame at a moment of its own choosing.

**The change.** A second way in, `compose_kept_strip`, beside the first,
which stays as it is:

1. **A strip is a whole job.** Rows `y0 .. y1`, the screen's full width,
   are drawn into the back picture, copied to the kept picture, and the
   screen on show is copied back over what was drawn, all before the job
   ends. The copies go over the renderer's own word of what it drew
   (`drawn()`), never over the rows asked; a strip that drew more than its
   rows ends the set. Between two strips the renderer owes nothing and any
   frame may be drawn.
2. **The kept picture is unusable from the first strip until the last has
   landed:** its state is None throughout, never "being copied", which a
   landing frame could turn to usable.
3. **When a strip is refused** (an error of its own, the kept picture
   untouched): a keep is asked for and not yet landed (`keep_screen` rides
   the next frame drawn, which must not be a strip); or the renderer
   doesn't know what its pictures hold, and would draw the whole screen
   whatever rows were asked.
4. **Strips belong together.** The service remembers the client, the
   wallpaper they were begun over and the next row owed. `keep_screen`,
   `compose_kept`, a new wallpaper, a stalled or dropped strip or a freed
   client ends the set; a strip that doesn't follow the last is refused.
5. **Every whole kept picture has a number,** new each time one is kept or
   composed. What is taken from it later (a face, in a pass of its own) is
   taken only while the number still holds; else the page is drawn again.
6. **A strip leaves the area cache alone** (nothing kept from it or found
   in it), so hidden strips don't push out what Today reuses.

**The caller's rules** (`shell/today/src/image/pages.rs`):

7. **A finger or a movement goes first.** A strip starts only when nothing
   is touched, moving, opening or due within the strip's expected time, as
   for the living sky's next step. A strip begun is finished; the next
   waits, for as long as it takes.
8. **One screen, or begun again.** Before each strip the page's list is
   built and compared with the first strip's by its commands' keys, picture
   versions included, and so are the look and the window floor's key: the
   floor is one picture for all programs, and an app opened between two
   strips paints its own there. Any other begins again from the top.
9. **In one go instead** after two restarts, and when a strip is refused
   because the pictures are unknown and Today, being still, shows no frame
   that would settle them. Only at a moment when nothing moves or is
   touched; until then it waits and the old face stays.
10. **Size:** 64 rows first, then by what the last strip took, for about
    8 ms, from 16 to 160 rows. The window floor, if it must be painted, is
    a pass of its own before the first strip.
11. **Today's kept screen is gone from the first strip,** so the shell
    (`kept_reused`) and a recording are told there, not at the last. The
    time Today has no kept screen was one pass; it is now the whole set:
    by estimate 80 to 200 ms a page, longer when a movement holds it. Today
    is on show all that time, and leaving it keeps it again; a return that
    finds no kept screen is drawn whole, as now.

**What it costs.** Not measured yet. The copies are the same pixels in
all: twice the screen, in strips. Extra are the page's list built and
compared for each strip, the wait for the engine at each strip's end, and
commands that cross an edge drawn in both strips, each clipped to its own.
It is counted before the commit: command words, blits, pixels and engine
waits for each of the seven pages in both looks, strips against one go.
Over a quarter more, and this section says why it is still worth it, or it
isn't built. The X51v's log gives the real figure: each face's line says
the page's whole time, its number of strips and the longest one.

**What it doesn't cut.** One large picture or a new set of letters is
loaded into the 2700G's memory in one step inside a strip. The strip after
a frame drawn whole first brings the whole screen forward into the other
picture (counted, and said in the face's line). Either can pass 8 ms.

**Proof before the commit** (PC): each of the seven pages in both looks,
strips of several heights against one go, the same to the pixel; a frame
shown between any two strips with its damage inside, outside and across the
strips' edges, both pictures then compared whole; a keep asked for right
before the first strip; a set begun with the pictures unknown, and with one
of them a frame behind; a page changed, a wallpaper changed, the window
floor painted by another program and a screen kept between strips, each
beginning again; an engine stall in a strip, the kept picture unusable and
Today whole; a face not taken after a keep came between; nothing drawn
while a finger is down or a movement runs.

**Four lenses.** Clever: on one core the work is cut at the picture's own
rows, not handed to a scheduler. Modern: as tiled drawing in today's
browsers. Legacy: no change. Better and faster: the longest stop left at
start aims to go from 50 to 90 ms to about 8, the page the same to the
pixel. **Memory:** a few words of state, no picture. **Security:** no new
way to reach another client's screen; the set belongs to one client.

## Amendment: a monitor on the sync connector (2026-12-26)

Claude's call, for R668 and the user's. What the monitor and the panel show,
and the switch in Settings, are the to pick. Nothing has run on an X51v.

**In plain words.** With Dell's cable or a dock, a monitor shows the X51v's
screen. Dell copied the whole screen by CPU for it, ten times a second at
most. Ours points the monitor at the picture that is already there.

1. **The monitor gets the 2700G; the panel is off, or lit by the processor's
   own LCD controller.** One set of timings in the 2700G can't serve both, and
   the panel is never fed a monitor's timing: the driver has no way to ask for
   it.
2. **No copy.** The compositor's own frame is shown, 1:1 or exactly doubled,
   the only sizes the X51v showed RGB right at.
3. **The driver never throws the board's switch.** CPLD `0x18` bit 3 is handed
   in by the caller, and stays unused until a watched run with approval.

**Beaten:** Dell's 10 frames a second and 6 MB a second of CPU copying.
**Declined:** one timing for both screens (the panel would run outside its
rating). **Cost left:** a panel lit by the processor reads main memory all the
time, about 37 MB a second at 60 pictures a second; off costs nothing.

## Open questions (for the user; none decided here)

1. **Can the 2D engine read system RAM after all?** A device test points
   a copy's source past the 2700G's 16 MiB (cheap; a hang is recovered by
   a soft reset). If yes, decisions 2 and 4 simplify a lot.
2. **DMA into 2700G memory:** throughput and CPU time for a full screen,
   versus the CPU's 14.5 ms. Decides how CPU-drawn tiles get to the
   screen.
3. **Copies on the device** (built into `rp-mbx`, emulator passes): do
   the direction bits, colour key and format codes behave as found? Is
   there a 16-bit format code that copies ARGB4444 unchanged (or is a
   16 bpp copy raw)?
   **Measured 2026-10-14 (`rp-mbx` on the device, docs/hw/2700g.md):**
   (1) **Not through 2D copy addresses.** The 2D engine decodes 32 MiB,
   local memory mirrored at 32 MiB and a constant (`0x1000008C`) at
   16-31 MiB. Decision 2 stands. The wiring rules out bus mastering (CS3 is
   a VLIO slave; no MBREQ/MBGNT pin configured: docs/hw/2700g.md); the
   3D core's fetches are untested but can only reach what the chip can
   address. (2) DMA
   writes 30 MB/s against the CPU's 33 MB/s, the CPU keeping 84% of its
   pace: no faster, but nearly free, so CPU-drawn tiles reach 2700G memory
   by DMA (alternative 4 joins decision 4 as the copier, not a separate
   path). (3) Plain, right-to-left and colour-keyed copies behave as
   found; full-screen copies 4.8 ms; **bottom-up does not** (bit 23 alone
   smears; Dell's driver sends such copies to the CPU); a **negative
   stride** on both surfaces does it in one command, exact, 4.2 ms full
   screen, the CPU idle (fifth run); strips (CPU queueing up to 4.5 ms for
   a 1 px scroll) and a scratch round trip (9 ms) also work and are slower. The ARGB4444 format code is
   still untested.
4. **The interface plane's format:** ARGB4444 dithered (the choice for
   SDRAM composition) assumes CPU dithering on flush; with GPU-drawn
   surfaces, is ARGB4444 still right, or RGB565 windows under an
   ARGB4444 glass layer?
5. **A completion interrupt for the 2D engine** (bit 10 of `0x12c` is
   used for queued commands in Dell's driver): if it works, decision 7
   uses it instead of vsync polling.
6. **How far the GDI layer goes in the first release:** which ROPs,
   `AlphaBlend`, printing-free subset; driven by the apps the goal is to
   run first.
7. **When to start the 3D core**, and how to time-box it (DESIGN.md
   requires it for GLES and DoomGLES).
