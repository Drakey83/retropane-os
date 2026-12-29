# rp-wmprobe's 3D scenes under Windows Mobile, 2026-10-23: Dell's own GLES driver at the stock clock

- **Unit:** the X51v, Windows Mobile 6.1, `rp-wmprobe` v2, run 1 (`CoreClock` absent: Dell's default, 99.67 MHz with the cores at divide 2), its window on top.
- **Log:** `local/rp-wmprobe-5.txt` (the PC's copy, whole); the lines below are copied from it. The reading is in `docs/hw/2700g.md` ("rp-wmprobe v2's fixed suite, twice more").
- **What is timed:** 20 frames, each cleared, drawn and swapped, back to back; Dell's `glFinish` returns before the render, so only swap to swap counts. The bare clear's 17.7 ms is one refresh of the panel: a swap waits for it. The "small" triangles have corners anywhere on the screen, so they are large.

```
gl: clear only: 17739 us a frame (20 frames drawn and swapped in 354794 us); two frames read back the same
gl: RGB565 texture bilinear: 24696 us a frame (20 frames drawn and swapped in 493932 us); two frames read back the same
gl: 2000 small Gouraud triangles: 486081 us a frame (20 frames drawn and swapped in 9721626 us); two frames read back DIFFERENT
```
