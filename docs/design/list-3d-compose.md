# A moving list composed by the 3D core (R414 route (a))

Status: **build steps 1-4 done; on in rp-today by default (`RP_TODAY_LIST_2D` turns it off), emu-apps pixel-exact on rp-v0.35.0; not yet run on the X51v** (R419: the 32-bit texel's alpha in blending is untested there). Contacts' letter strip is composed as the list's overlay (R420) (2026-11-25).
Ruled by the starting session for the owner: build it in full, pixel-exact
against today's 2D look; the video plane is not an option (a look change).

## A list slid by the display while it moves (R524, 2026-12-16)

Status: **measured on the PC only; not built, not run on the X51v.** The owner
wants to try it there and choose ("I'd like to at least see the 90fps look on
device to choose for myself"); the 3D compose stays the look until he does.
The line above ("the video plane is not an option") was ruled with no
measurement; this is the measurement.

- **Why:** Music's song list renders in 17-19 ms, over a refresh by itself
  (today-0146: 36 fps), so no saving around the render reaches 60. A page
  moved by the display costs no render: Today's pages moved at 90 fps in the
  same run.
- **Rule 0.** Windows Mobile's `ScrollWindowEx` moves composed pixels and
  drags the backdrop with them; a modern compositor blends every layer again
  each frame, which is what the 3D core can't do here in a refresh. Ours: the
  rows once in an ARGB4444 picture that the display itself lays over the
  backdrop, and only the thin parts of the backdrop that changed repainted.
- **The streaks.** They stay with the screen and show only under glass. Over
  the lit backdrop alone they showed in every gap: up to 173 of 255 off. So
  each frame the 2D engine puts the plain backdrop behind what is not glass,
  and the lit one back where glass has come, in the commit that moves the
  layer (both in one blanking, or the gaps would trail the rows).
- **Measured** (`RP_PLANE_DIFF=1 cargo xtask motion-cost`, gap rows and side
  margins repainted): Tasks, Notes and Calendar's agenda: a 4 x 4 block's mean
  median 1 of 255, 95% within 2; a single pixel median 6-10, 95% within 15
  (the 16-level picture's dither, as on Today's pages); the gaps' median and
  95% 0. 20-32 rows of 440-448 px repainted a frame there. Music's list isn't
  in this tool yet.
- **What is behind the rows is told by the glass itself** (the same evening):
  the lit copy under the pieces the 3D compose lights (`lit_pieces`), the
  plain backdrop everywhere else. The agenda's heading and the cards' corners
  are then right; after a list's first moving frame, 4 x 4 means are at most
  8 off in Tasks and 47 in the agenda (95% within 2). Most moving frames turn
  20,000-44,000 pixels behind the rows (Notes' opaque paper: none).
- **Built, host-tested, nothing calls it yet** (`rp_graphics::slide`): which
  parts turned between two frames' glass, exactly and each once (200-284 parts
  in most frames of a list of 45-row cards, most of them corner rows); and
  the rows' picture, each content row kept twice, 512 rows apart, so any
  window is one run of rows for the display and nothing is ever moved or
  begun again (480 x 1,024 at 2 bytes: 960 KiB of video memory).
- **Built as a whole** (later that night, `rp_graphics::slide`): with the
  switch on, a moving list's frame draws the rows that changed into the
  picture (32-bit after all: the fades meet the rows at their inner edge,
  where a 16-bit picture's step against the 2D engine's pixels could show as
  a line; 1.75 MiB of the pool), cuts the middle from the 2D frame's damage,
  and hands both in as one commit: the 2D engine draws the rest of the frame
  (the fades, the window's edges, the chrome), then the backdrop behind the
  rows where glass came or went since that screen's last (under the same
  fence, `Mbx2dRenderer::behind`), and the layer moves with the flip. The
  display has no free plane above the layer (two planes and the pointer),
  so the fades can't sit over it: the layer shows only the rows between
  them. A list that stands still, can't slide, or whose layer another client
  takes is handed back in one commit (the middle drawn by the 2D path, the
  layer off). The 3D compose's scene is closed where it lies first
  (amendment P: the layer only with the core idle).
- **The switch:** Settings' motion page, LISTS: Slid / Drawn, kept on the
  card (a record from before it reads Drawn).
- **Shown on the X51v (slide-1 to slide-12, 2026-12-16/17, today-0147 to
  today-0158, unattended, switch forced on):** the estimate of ~2 ms for the
  commit was wrong. slide-12, the first replay slid whole (22 slides, 178
  frames), ran Settings-like lists at 30-55 fps, where Drawn runs them at
  56-61. A slid frame's CPU is about 49 ms:
  - the new rows 16.6 ms: drawing 7.2, writing 7.2 (the 2700G takes the
    CPU's stores at about 12 MB/s, as its DMA);
  - the backdrop behind them 11.8 ms;
  - the 2D frame 16.5 ms.

  By a host count of the same frame, 170 of its ~230 blits are the
  backdrop's own pieces: one-row slivers at each card's rounded corner,
  where the backdrop turns between plain and lit as the card moves.
- **Fixed on the way, each from its run's log:**
  - a frame handed in before the slide's own move landed;
  - a still list with a changing picture held a slide;
  - the compose's ring held the pool;
  - a fixed 512-row ring outgrew the pool (now twice the list's area);
  - a refused picture left its client open;
  - the twins written twice (now copied by the 2D engine);
  - the rows forgotten between drags;
  - a live slide meeting a list of another size freed the picture under the
    layer and stayed live, so every later list went by 2D alone.
- **Why it can't match the 3D compose on a glass list:** the backdrop seen
  through a card must change on the screen as the card moves. The 3D core
  does that in its one pass. The slide can only do it with the 2D engine's
  copies, exact to the corner's curve (the owner's photo of 2026-12-05
  rejected square glass corners). On a list without glass the slide would
  need only its new rows.
- **Where it stands:** in the kit for the owner's pick, the switch on
  Drawn, both looks' numbers on the test card.
- **Not kept:** the faded edges built from the rows picture. They gave no
  win against the code before them on the host (232 blits against 255),
  and drifted one 565 step from the CPU's look. R524's row has the stop
  rule.

## The problem

Every app's list (`rp_app::scroll::List`) is translucent glass rows over the
window's still aurora backdrop. When it moves, every pixel of the window
changes, and moving composed pixels would drag the backdrop with the rows
(a look change). The 2D renderer composes the window each frame: copy,
blend, dither (16 Mpx/s), convert (32 Mpx/s). After e8e2911b (overdraw cut)
and 53dc0e2f, priced by `cargo xtask motion-cost` (median ms): agenda 30.0,
Tasks 36.0, Notes 42.2, Contacts ~45.

## Rule 0

- **Windows Mobile / Dell:** `ScrollWindowEx` moves composed pixels and
  repaints the exposed edge; a GDI list over a still picture flickers or
  drags it. Early Android's ListView did the same (blit and redraw edge).
- **Modern (iOS Core Animation, Android RenderThread, Wayland compositors):**
  each layer is a GPU texture; the list's content is cached in a tiled
  layer, the compositor blends layers each frame, so only new content is
  rasterized and the per-frame cost is texture blending.
- **Ours:** the same shape on the 2700G's tile-based 3D core: the rows
  rasterized once by the CPU (the CPU renderer is the look's reference, so
  the content is exact by construction) into a ring texture whose V wraps,
  only newly exposed strips drawn and twiddled; the core blends in its tile
  buffer and dithers on output with the matrix the 2D renderer already
  copies (`DITHER_3D`), so the dither and convert passes vanish. Beyond the
  modern compositor: tiles are classified per frame, so a tile pays only
  the layers it needs (below), and only tiles that change are listed
  (ADR-0026 rule 1).

## The price, corrected (motion-cost, `price_3d`)

The hand-over's ~24 ms for Contacts counted one textured layer a tile
(5.20 bare + 5.6 textured = 10.8 us). The rows are a second, translucent,
textured layer. Run LIM (X51v, 16-bit target): 5.18 us a tile per
translucent layer; its texture fetch was not separated. So two full layers
cost 16.0-21.6 us a tile. Priced per frame from the real damage (median,
ms): **Contacts 32.6-42.7, Notes 30.2-39.6, Tasks 25.3-33.1, agenda
21.3-27.8**: better than 2D, but not 30 fps for every list.

### What makes it fit: per-tile layers

The region array lists each tile's own objects (ADR-0026 D1 A: ours to
write). Per tile, from the rows texture's alpha at this frame's offset
(the CPU knows it: it drew the strips):

| Tile kind | Objects | Priced a tile |
|---|---|---|
| Rows opaque over the whole tile (Notes' paper, opaque rows) | the rows texture alone, no blend | 10.8 us |
| Glass of one colour or a horizontal gradient, no content | backdrop texture + a flat or Gouraud translucent quad (exactly what LIM measured) | 16.0 us |
| Glass whose rows are each one colour (a panel's body), no content | backdrop texture + a flat translucent quad per run of rows of one colour | 16.0 us |
| Glass with content (text, icons) | backdrop + rows texture translucent | 16.0-21.6 us |
| No rows (gaps, past the list's end) and unchanged since last frame | none (not listed) | 0 |
| No rows, changed | backdrop texture alone | 10.8 us |

### Counted (build step 1, 2026-11-25)

`cargo xtask motion-cost` now sorts each moving frame's tiles from the
list's own pixels (`CpuRenderer::draw_moving`, the rows texture's content
and alpha) and prices the frame from the kinds. Mean tiles a frame:

| List | opaque | flat | banded | content | bare | still | priced median (worst) |
|---|---|---|---|---|---|---|---|
| Contacts | 24 | 0 | 942 | 578 | 31 | 55 | 28.3-31.9 ms (32.3) |
| Tasks | 0 | 0 | 977 | 300 | 0 | 0 | 22.7-24.5 ms (24.6) |
| Notes | 4 | 666 | 243 | 607 | 12 | 0 | 27.2-30.9 ms (31.0) |
| agenda | 0 | 0 | 679 | 343 | 46 | 0 | 18.8-20.8 ms (21.5) |

The first count (flat = one colour or a linear gradient only) put almost
every glass tile in "content": Contacts 1,521 a frame, 28.3-37.7 ms, under
30 fps at the high rate. **Rule 0 again, before building on:**

- **Vendor / textbook:** a compositor (Core Animation, SurfaceFlinger, a
  Wayland compositor) blends each layer's whole texture over the next in
  every pixel it covers; the GPU pays a texture fetch per layer per pixel.
- **Modern, the best today's tools allow:** the content's own pixels decide
  what each tile needs, read offline from the reference renderer: the
  glass is a panel's body, a colour per row (`PanelArt::rows`), so most
  glass tiles are rows of one colour each with no text.
- **Ours:** such a tile ("banded") is drawn as flat translucent quads, one
  per run of rows of one colour, over the backdrop texture: one
  translucent layer over the tile's pixels with no rows-texture fetch, and
  exact (the core's blend of a flat colour is the rows texture's blend of
  the same texel). Only tiles with text, icons or edges ("content") fetch
  the rows texture. Contacts' content tiles fall from 1,521 to 578 a frame.

Every list now prices at 30 fps or better at both ends of the range
(the rows' texture fetch 0 or 5.6 us a tile). 60 fps (16.7 ms) is not
reached by any: the floor is the listed tiles' 5.20 us bare cost and the
backdrop texture's 5.6 (Contacts: ~1,575 listed tiles, ~17 ms before any
blend). Owed: the device's own rates (R419) and frame times (R381).

## The design

1. **A list marks its window** in the frame (`Cmd::Moving { r, offset }`,
   rp-draw): commands inside `r` are content at `y + offset`. The 2D
   renderer leaves `r` out (ADR-0030's "later B": not drawn under).
2. **The rows ring:** an ARGB8888 texture 512 x 512 (V wraps,
   `address::WRAP`), content row `y` at texel row `y mod 512`. A frame
   whose offset moved by `dy` draws the exposed `dy` rows of `r`'s
   commands with the CPU renderer into a strip buffer (SDRAM), twiddles
   it into the ring (ADR-0034 C1: CPU-reordered; DMA where it wins). A
   change in place (a row pressed) redraws that row's band the same way.
3. **The backdrop texture:** the window's floor picture (RGB565, already
   quantised: exact), uploaded once per backdrop, twiddled.
4. **The render:** the window's changed tiles, each with its own objects
   (the table above), into screen 0 inside the safe region, then the
   window copied into screen 1 (amendment P rule 5, R-B), or the copy
   variant when the scheduler can't start behind the scan.
5. **The look, exact:** the CPU renderer's layer is the reference's own
   pixels; the core blends `(s x a >> 8) + (d x (256 - a) >> 8)` where the
   reference mixes by `/255`: within 2 a channel at 32 bits, the same
   tolerance the 2D renderer holds against the reference today (its 37
   tests); dithered by the same matrix (`DITHER_3D` = the model's
   `DITHER`, run P2). The guard test composes a list on both models and
   holds both to the reference.

## Build step 3: the two blockers, rule 0 first (2026-11-25)

Reading `drivers/mbx3d-render` before building found two things the
design's table didn't settle.

**(1) A tile lists every quad that touches it, and the scene holds 64.**
Per-tile kinds need each tile to list only its own layers.

- **Vendor / textbook:** Dell's GLES driver bins each triangle into every
  tile its bounds touch (the tile accelerator); so do today's tilers
  (PowerVR Rogue, Mali, Adreno). Something drawn only in some tiles is
  split into per-tile geometry or masked by stencil or depth. Here that
  would be a quad per run of tiles a kind, per tile row, per layer, or
  a flat quad per run of rows for banded glass: hundreds a frame, past
  the 64 slots and ~25 words each rewritten every frame.
- **Modern, the best today's tools allow:** we write the region array
  and the object lists ourselves (ADR-0026 D1 A, no tile accelerator), so
  a tile's list can be **any subset** of the scene's objects, not the ones
  its geometry touches: the list is the lever, not the geometry.
- **Ours:** few whole-window objects, each tile choosing its own:
  the backdrop texture (opaque), the rows ring translucent at 1:1, the
  ring opaque at 1:1, and **one band object per 8-pixel column that
  samples the ring at a constant U** (that column's texel centre, point
  sampled): a banded tile's rows are each one colour, so every pixel of
  a row reads that row's own texel, exact. The ring already holds every
  row's colour, so this is the band texture for nothing: no second
  texture, no upload, and 16 distinct texels a tile instead of 128 (the
  texture cache holds them). 3 + 60 = 63 objects, under 64. Each tile's
  kind comes from per-row class bits (all opaque, all clear, one colour)
  for each 8-pixel column, worked out as the rows are drawn into the
  ring, then ANDed over the tile's 16 rows: opaque lists the opaque ring;
  banded the backdrop and its column's band; content the backdrop and the
  ring; bare the backdrop. The renderer gains a selection (`Select`:
  four column masks a tile row, each with the objects it allows) and
  lists, for each tile, the objects that touch it **and** its kind
  allows; the list cache keys by the result, so at most ~63 distinct
  lists. A one-colour or vertical-gradient tile is banded; a horizontal
  gradient goes as content (exact, the fetch's cost): Gouraud quads per
  tile would need a slot each.

**(2) A rendered tile is written whole, and windows aren't on the tile
grid.** The core also dithers from the target's first pixel.

- **Vendor:** Dell renders the whole surface; a window off the grid is a
  scissor inside a full-size buffer, which the compositor then copies.
- **Modern:** an off-screen layer rounded up to whole tiles, then the
  exact window copied into the screen (Android HWUI's layers): here a
  second copy of the window, ~3.7 ms for Contacts.
- **Ours:** the target starts at the window's top left rounded **in** to
  the 4-pixel grid (the core's dither runs from the target's first pixel;
  the 2D frame's from the screen's: a target off the grid would shift
  the matrix, a seam), and is **sized down** to whole tiles (and at most
  512 rows, the ring's). The window's leftover edge (at most 3 rows at
  the top, 15 at the bottom, 7 columns at the right; none across for a
  full-width list) stays in the 2D frame's damage with the list's
  commands, drawn by its normal path in the same frame (G2: 2D first,
  then the render, which writes only inside the window). Nothing outside
  the window is written, no copy is added; the edge costs at most ~18
  rows of 2D compose (~1.6 ms at 0.19 us a pixel, usually less).

**Which rows the ring must draw.** Rows are redrawn only when what draws
them changed: each content row gets a key, the list's commands' own keys
(`rp_draw::changes`, the damage keys) in content co-ordinates folded in
drawing order over the rows each touches, with the row's number. A row
whose key matches the ring's is not drawn; a fling draws only its newly
shown rows, a pressed row only its own (Android's display-list diff, per
row). An app skipping rows outside its window changes no key of a row
inside it.

### Built (steps 3-4, 2026-11-25)

`services/graphics/src/compose.rs`: `Graphics::frame_moving` (rp-today's
frame call), `lend_rows` (~50 KB of the RAM pool), `eligible` (the list
must be the only thing drawing in the area over a floor picture; else
the 2D path, logged with its reason). Renderer: `set_select`/`set_kind`
(per-tile objects), `set_quiet`, `reset` (the scene's room kept and made
again in place: no 6 KiB renderer on a deep stack), Morton `twiddle`.
Guard (`services/graphics` tests `moving`): over five frames (a move of
13, a row recoloured in place, a move of 48, a pull past the top) the 3D
path at 32 bits is within 2 of the CPU reference, on screen within one
RGB565 step of the 2D path, outside the area identical; a move of 13
drew 13 rows, a recolour its 30. rp-today: +~24 KB load, made room by
building cold code for size (ADR-0005 rule 8), 947,240 B of the
950,272 B area; zeroed RAM +7.5 KB (the lent 3D state).

### The emulator mismatch (2026-11-25)

With the compose on, emu-apps' kit11 screen differed in 108,000 pixels
(x 0-479, y 164-388, the list window's area). Proven before any fix: every
one of the 54,000 pixel pairs there read as one ARGB8888 word (alpha
0xFF) whose colour is within 4 (median; 21 at the 99th percentile) of the
wanted backdrop nearby. The 3D core computed the right colours and wrote
them 32 bits a pixel into the RGB565 screen: rp-v0.34.0's `m3_render`
wrote only `0x650` layouts 1, 3 and 6, and the screens' target is 9
(RGB565 with run P2's dither, `Picture::screen`). The host model writes
every layout, so the host guard passed. Fixed as a class in the fork
(rp-v0.35.0, `mbx-3d-writeout`): the model's whole write-out ported (every
layout, the dither, `0x644`'s halving). emu-apps refuses an emulator
without it and requires a `3d list:` line with frames composed.

**What emu-apps and motion-cost show the compose does:** motion-cost's
drags, by `eligible`: Tasks 23 of 23 frames by the 3D core, Notes 23 of
23, Calendar's agenda 23 of 23, **Contacts 0 of 23 (`Covered`)**: its A-Z
letter strip (26 glyphs at x 443-466) is drawn after the list, inside the
window. emu-apps (taps, few drags): 4 frames composed, 129 by 2D, the
last for `Covered`.

### The overlay (R420, 2026-11-25)

- **Vendor / textbook:** Android's fast scroller and Windows Mobile's index
  strip are painted over the list by the window's own paint each frame; a
  GPU compositor makes such an overlay a layer of its own.
- **Ours:** the commands after the list's that draw inside the area
  (`Frame::over_cmds`, one definition for the key, the check and the CPU)
  are drawn once by the CPU into an overlay texture (texel = the area's
  pixel, ring-shaped), again only when their key changes
  (`changes::over_key`), and composed as one quad over their box of tiles
  in the scene's 64th slot. Every tile kind allows it and the selection
  lists a quad only in the tiles it touches, so only those ~93 tiles pay
  (~0.5 ms a frame, where leaving the strip's columns to 2D was ~3.8 ms).
- **What it can't be:** a fill or gradient sets its pixels to itself over
  the floor (the look's rule, `set_columns`), which a layer laid over the
  rows can't; so the overlay takes text and pictures only, and a fill over
  the list keeps the 2D path (`Covered`). Precomposing fills over the
  floor's rows was exact but cost ~3.5 KB of rp-today's full image area.

### The edges' fades (2026-12-16)

A list's cut edges fade into the page ([scroll-cue.md](scroll-cue.md), "No
edge is a hard line"): two quads of the backdrop's own texture over the
rows, under the overlay, their alpha on their corners. Their two slots came
from the lit pieces, which go three a panel: 28 in the narrow layout and 43
in the wide, so nine panels and fourteen where it was ten and fifteen; no
list of any app holds fifteen (`every_app_list_composes_while_the_pen_drags_it`
walks them all). A fade that comes, goes or grows marks its own tiles.

### The glass streaks (R536, 2026-12-05)

The owner, 2026-12-05: "the glass planes should be universal ... universal
means universal". Since that day Aero glass in an app's window reads the
backdrop's copy lit by the streaks (`Mbx2dRenderer::set_floor_frost`), on
every frame the 2D engine draws. A composed list laid its rows over the
plain backdrop: `cargo xtask emu-apps` found Calendar's list of calendars
without streaks in its two panels (40,785 pixels off the 2D path's
picture), at rest too, since the last composed frame stays on screen.

- **Vendor / textbook:** Vista's compositor gives each window's glass a
  pixel shader pass (blur and a streak texture, two textures on one
  polygon); a phone compositor would mask a light layer by the panel's
  shape in a second texture stage or in the target's alpha. The X51v's
  target is RGB565 (no alpha kept) and this driver gives a polygon one
  texture.
- **What can't hold them:** the streaks stay where they are on the screen
  while the glass moves (so not the ring's texels, which move with the
  rows), and they are lit only under glass (so not the one backdrop).
- **Ours:** the lit copy is a second backdrop texture (512 KiB, made only
  while a list has Aero glass), and each Aero panel of the list is three
  opaque quads of it between the backdrop and the rows
  (`compose::lit_pieces`): its top rows, its body, its bottom rows, the
  corners cut by a 45-degree line fitted to the panel art (half the
  radius: against the art's corner rows, which start 6, 4, 3, 2, 1, 1, 0
  pixels in, two pixels a corner off, the best any straight cut does; the
  circle's tangent, tried first, left four). Under
  the glass these are the 2D path's very pixels (the same lit copy), and
  the core's hidden-surface removal textures only the nearer of the two
  opaque layers, so a lit tile is priced between nothing more and one
  textured layer more.
- **Where the slots came from:** the scene's 64 slots were all taken (60
  band objects, one an 8-pixel column). A band object is now a pair of
  columns wide (16 pixels, 30 objects; a tile is banded when its pair is
  one colour a row), which freed 30 slots for the pieces: ten panels in
  the area. A list with more, or a panel crossing the area's sides, goes
  by the 2D path (`Why::Glass`), streaks and all.
- **Measured (the model, `a_moving_lists_aero_glass_has_the_streaks_as_the_2d_paths`):**
  every pixel of the area within a step of RGB565 of the 2D path's but
  16-25 of 192,000 a frame, all in a corner's cut (two a corner at most:
  the 2D path lights each corner row from its first pixel that isn't
  clear, the curve itself). The device check (`check_compose`) reads the
  lit copy under the pieces.
- **The emulator's check (`cargo xtask emu-apps`):** it holds each screen
  to the 2D model's picture pixel for pixel. Under this glass (82% opaque
  over a bright backdrop) the two engines round a step of RGB565 apart in
  about a pixel in three (Calendar's calendars: 15,433 pixels, none past
  a step but 16 in the corners' cuts; the host test of the two paths
  finds the same with or without the streaks), so under the lit pieces of
  a list the image composes the check allows one step, and anything in a
  corner's cut (`Piece::slack`); every other pixel exactly, as before.
- **Priced (`cargo xtask motion-cost`, 2026-12-05):** the low end as before (median 21.3, 22.7, 18.8 ms for Contacts, Tasks, Calendar: the core textures only the nearer opaque layer), the high end one textured layer more a lit tile (29.9, 31.7, 26.3 ms; worst 30.7, 32.0, 27.8), all 23 frames of each drag still by the 3D core; Notes' sheets have no Aero glass (22.7-25.8). Banded tiles fell 4-7% to content with the bands a pair of columns wide. The X51v decides between the ends (R537)
- **Not proven on the X51v:** an opaque textured quad with a slanted edge
  (the pieces' corner cuts; every quad of the compose before was a
  rectangle), two opaque layers costing as one (the price's low end), and
  the look itself (R537).

### See-through fills on the glass (R538, 2026-12-05)

`cargo xtask emu-apps`, once its walk opened the ring's pages: Applications
with no icon pack draws a letter tile for each program, see-through in the
light look, on the glass cards. 190 pixels were 2 to 9 steps of RGB565 from
the 2D model's, all in the tiles where a streak falls. The host probe (a
see-through fill on a list's Aero panel, 3D against 2D): 4,600-5,753 pixels
of 307,200 past a step; opaque fills exact.

- **The cause:** a see-through fill writes the backdrop first, then
  blends (ADR-0023 rule 3: the 2D engine never blends over what a panel
  left). The 2D path wrote the plain backdrop; the compose's lit piece
  spans the whole panel, so the fill's texel lay over the lit one.
  Contacts' divider lines (`0x28FCFDFD`, a pixel tall, on every card) are
  the same case, unseen only because the emulator's Contacts is empty.
- **Vendor / textbook:** a compositor with a destination-alpha target
  blends the fill over the finished glass (one more blend a pixel, and the
  2D engine reading back what it wrote); the first fix tried here sent any
  such list to the 2D path (`Why::Glass`), which put Contacts' drag back
  at 36.8 ms a frame (0 of 23 frames by the 3D core).
- **Ours:** one rule both paths read (`rp_draw::on_glass`): a see-through
  fill or gradient wholly on an Aero panel's glass, off its corner
  squares, starts from the backdrop the glass reads, the lit copy. The
  streak runs on under a divider or a tile as under the card (the owner:
  "the glass planes should be universal"), the 2D path's copy costs what
  it did (another source address), and the compose needs nothing new.
  A fill across the glass's edge, or a panel that isn't Aero on it, still
  starts from the plain backdrop: such a list goes by the 2D path.
- **Measured:** the host test
  (`a_see_through_fill_on_a_lists_aero_glass_has_the_streaks_under_it`)
  holds five see-through cases to a step of the 2D path's and the device
  check's reference to none wrong; `emu-apps` passes with all seven
  programs; motion-cost: Contacts, Tasks, Calendar and Notes 23 of 23
  frames by the 3D core, their prices as before.
- **Not proven on the X51v:** his eye on it (R537, 4).

## Checked against each rule

**ADR-0030 (graphics service).**
- G1 (amended by ADR-0034 C5: layers): the list window is a layer the 3D
  core composes over textures it owns; glass over it stays 2D outside the
  window. Holds.
- G2 (one queue: 2D frame or 3D render, never at once; run FT's ~220 wrong
  pixels): the 2D frame lands first, then the render, then the copy.
  Holds; the overlap stays off.
- G3 (handles, quotas): the ring (1 MiB) and backdrop (512 KiB) are pool
  blocks under rp-today's quota; a refused allocation falls back to the 2D
  path, reported. Holds; the quota must grow (ADR-0027 watch item).
- G4 (a library in one process): rp-today lends `ThreeD` to `Graphics`
  (today it passes none, `shell/today/src/main.rs` ~1827: 2D only, 3D
  refused with `No3d`). Needs ~5 KiB more zeroed RAM: a budget step.
- "3D state lent, not held": kept; only rp-today lends it.

**ADR-0034 amendment P.**
- Rule 1 (safe region, screen at `0x0`): the render targets screen 0.
- Rule 2 (while the core draws, the display reads only the safe region):
  the video plane stays off in these frames (it is not used: look rule).
- Rule 3 (the core draws off screen, the 2D engine copies), as changed by
  P1 = C: straight into screen 0 behind the scan, else the copy variant.
- Rule 4 (planes outside the region only in frames with the core idle):
  no pan or tall glass picture in a list frame. Holds.
- Rule 5 (R-B: screen 0 the only picture shown while the core works;
  2D's frame reaches screen 0 first; the area copied back into screen 1):
  the frame order of the design, step 4.
- Amendment E (cures by clock, screen 1 only): renders into screen 0 take
  none; a copy-variant render into screen 1 takes them at divide 1.

**ADR-0035 (clocks).** Rules 1-2: the core runs at the self-test's rung or
Windows Mobile's; nothing here changes a clock. Rule 6 (the guard in the
3D clock's tail after a burst): a fling is a burst; the guard's check runs
after it. Rule 8: no clock change mid-list. The prices assume the shipped
rung (LIM's clock); at divide 1 they fall ~1.45x, which this design does
not count on.

**ADR-0024 (the 3D core, reverse engineered).** M4's own path (our objects
and region array) only; nothing from Dell's GLES. Holds.

**ADR-0026 (own 3D renderer).** Rule 1 (only changed tiles): the region
array lists the window's changed tiles with per-tile objects. Rule 2 (the
CPU sleeps; D3 fallback: a timer at the predicted finish): kept. Rule 3/D4
(state written once): the two textures' words set once per list. Rule 5/D6
(one owner): through `Graphics`. D2 tiles exact (T1); D5 target at any
offset (T3). The 32-bit texel's alpha in blending is **untested on the
device** (`upload32`'s note; version 24 drew it opaque under Dell's combine
word): a device check (GC-style, one render against its picture) before
the rows texture is trusted; ARGB4444 is the measured fallback but loses
precision (not exact), so the fallback for an untrue 32-bit alpha is the
per-tile flat/Gouraud glass plus content as ARGB4444-free opaque cut-outs,
designed when the check answers.

## Build order (each a commit, host-tested first)

1. Tile classification counted on the host (motion-cost: per app, the tile
   kinds above), the price per app from it.
2. `Cmd::Moving`, the 2D renderer leaving its window out, the CPU strip
   renderer and the ring (twiddled writes), host-tested against the CPU
   reference.
3. The 3D compose on `Graphics` with per-tile objects; the guard test on
   both models (2D path vs 3D path vs reference, dither included).
4. rp-today lends `ThreeD`; budgets; emu-apps.
5. A device run (owner's go): the 32-bit alpha check, the per-tile rates,
   the frame times (R381).

## Room in the pool (R559, 2026-12-06)

The owner's run os-0009 found Contacts' list composed 46 frames and refused
183, the last reason room (`Why::Memory`): the compose gives its ring,
backdrop, lit copy and overlay (3 MiB) back each time a list rests, and
Today's pages' rebuild ahead took the pool meanwhile, so the next drag found
no 1 MiB block. Windows Mobile had no compositor to feed; Android and iOS
trim what isn't on screen when the app in front needs memory. Ours keeps
ADR-0027 (a client gives back, the service never evicts), as the radar
does: a list refused for room has the pages lend their pictures (Hourly's
2.3 MB first, then Now and 10 Day), not made again while the app is open,
made again once Today is back and still. The log names the pool's free
bytes and largest block at each refusal; emu-apps fails on any refusal for
room; `a_list_refused_for_room_composes_once_a_client_gives_some_back`
holds the service's half.

## The rows drawn while the page is still (R813, 2026-12-15)

The X51v's log (today-0098) timed what a list page cost at its first
composed frame: every row of its window drawn by the CPU in one go, 320 to
432 rows, 280 to 378 ms with the loop held. It came at the page's opening,
at each tab and at each jump by letter, so a finger that came soon after
found nothing moving.

- **The usual way:** a toolkit paints a scrolling layer the first time it
  moves, or a tile at a time as it comes into view, and the hitch is at the
  touch.
- **Ours:** the ring keeps its rows by what they show, not by when they
  were drawn. So the loop draws a still page's rows into it 8 at a time in
  the passes nothing else wants (`Graphics::rows_warm`), then its
  backdrop's copies. Any frame that comes first goes by the 2D path, when
  more than half of the window's rows are new to the ring (`Why::Cold`).
- **Why it wins:** the first frame under a finger has only the rows it
  scrolled in to draw, and nothing is drawn twice. Held by
  `a_still_list_s_rows_are_drawn_before_a_finger_comes`: the pixels are
  those of a frame composed cold.
- **A picture moving in a still list** (the Music card's record and its
  meters) is the 2D path's: the 3D path would have the CPU draw that
  picture's every row, every frame. A frame whose list stands where it stood
  and has more than 64 new rows (a row pressed is 44) goes by the 2D path,
  and its rows are drawn ahead only once the picture has been still for 120
  ms.

**Measured (unattended motion replays, X51v, 5% volume):**

| Run | Slowest finger movement | Music's Songs drags | Calendar's drags |
|---|---|---|---|
| today-0098 (before) | 10.5 fps | filed as repaints | 46-50 fps |
| today-0099 (rows drawn while still) | 25.7 fps | 27.7, 25.7, 33.1 fps | 38-47 fps |
| today-0100 (the still list before any page drawn ahead) | 30.1 fps | 30.1, 34.2, 32.5 fps | 40-47 fps |
| today-0101 (the backdrop held by the screen's rows) | 31.2 fps | 35.6, 31.2, 32.2 fps | 38-44 fps; first frame 9 ms of CPU, was 84 |
| today-0102 (a frame's keys made once, `Frame::stamp`) | 30.5 fps | 35.8, 30.5, 32.1 fps | 38-48 fps |
| today-0103 (tiles marked a row at a time) | 30.4 fps | 31.6, 30.4, 34.6 fps | 39-49 fps; the compose 2.6 ms a frame, was 4.5 |
| today-0105 (the render's end looked for at the learned pace) | 30.1 fps | 32.3, 30.1, 33.6 fps | 43-50 fps |

The keys made once took 97 ms of a Calendar drag's CPU down to 10, but
not its frame rate: the whole compose stayed at ~4.5 ms a frame. ~2 ms of
that was ~1,500 tiles marked one by one, two divisions each on a CPU with no
divide instruction; marked a word at a time (`Tiles::add_rect`,
`Renderer::invalidate_tiles`) it is ~2.6 ms, ~1.5 of it the objects placed.

**The render's end seen late** (today-0103): each drag opens the scene again,
which forgot the core's learned pace, so the first look at each render came
at Windows Mobile's clock: 33, 26, 23, 20, 18, 16 ms for renders of 14. The
pace is the core's, not the scene's: kept (`Renderer::reset`), and a new
renderer starts at the X51v's (`PACE_START`). Today-0105: 15 to 20 ms from the
first frame.

Two things undid the rows drawn ahead:

- **One frame, three jobs** (today-0099). Home's pages and Today itself are
  drawn ahead in the same `Frame` the still list is kept in, so the list was
  gone before its rows were in. A still list's rows now come first; those two
  wait for them.
- **The backdrop copied whole when the window grew** (today-0100). A drag
  folds the page's large title, so its window grows as it starts (Music's
  376 rows to 416), and the backdrop's texture, held by the window's own rows,
  was read again out of the 2700G: about 60 ms at its 12 MB/s, inside the
  first frame of every drag (84 ms of CPU in Calendar). It is held by the
  screen's rows now, wrapped at 512 as the ring is, so only the new rows are
  read (`back_lacks`, `store_back`). Held by
  `a_window_that_grows_copies_only_its_new_backdrop_rows`.
