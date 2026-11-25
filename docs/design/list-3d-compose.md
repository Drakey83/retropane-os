# A moving list composed by the 3D core (R414 route (a))

Status: **design, checked against its ADRs; build step 1 done (tile kinds counted and priced), `Cmd::Moving` and the CPU strip renderer built** (2026-11-25).
Ruled by the starting session for the owner: build it in full, pixel-exact
against today's 2D look; the video plane is not an option (a look change).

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
