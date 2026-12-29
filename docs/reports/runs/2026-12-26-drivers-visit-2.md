# Drivers' visit 2, the loader part, 2026-12-26: the scaler's places, small triangles, the microphone

- **Unit:** the X51v at our loader, 12:26 to 12:29 PM; the coordinator session's runs. Each program went home by itself. Another battery since about 12:24 PM, 35.1 C at 12:25.
- **Images (sha256):** `rp-blend` with `RP_BLEND_SIGS=C` `3da0503c...`, `rp-tabench` with `RP_TABENCH_SPOT=1` `0bdac690...`, `rp-tone` with `RP_TONE_MIC=1 RP_TONE_LEVEL=5` `92d64609...`.
- **Logs, whole:** `local/rp-blend-phase-20261226-1230.txt`, `local/rp-tabench-spot-20261226-1230.txt`, `local/rp-tone-mic-20261226-1230.txt`.

**No driver's standing against Dell's changed:** none of the three measures something Dell's side was measured at. They settle how to make ours better.

| Question | Found | What it proves |
|---|---|---|
| Where does the scaler take each pixel from, and are a table's weights used as written? | 8 of 8 holes read; one rule explains all 52 lines | the rule below. Linux's words put a picture enlarged 2x about 1.5 screen pixels too low and half a pixel right |
| Small triangles at Half-Life's clock (125.67 / 1) | **wrong pixels in 79 of 80 frames,** 40 at most of 307,200 | the clock, not the reading: reread at Windows Mobile's clock they are still wrong |
| The same at the OS's clock and at 125.67 / 2 | 0 wrong in 80 frames each | the OS's clock is safe for these |
| The microphone's four boosts | the note heard at 4 of 4, rising as asked | the boosts work. Which is best is not settled |

## The scaler

Both directions, in 1/2048 of a source pixel, `k` the output pixel:

    place = k * step + first        first across = SHCTRL's high half - 4.0
                                    first down   = SVCTRL's low half, whole pixels dropped

rounded **down** to the eighth of a pixel below; the weights are the table's at
that eighth, 64 one. `SVCTRL`'s high half moved nothing (the brightness was
read, not the colour). `tools/scaler-filter/places.py` works out the grey the
rule shows, the filter included, and holds it to the log: 52 of 52 lines, at
most 4.4 of 255 off (about one step of a weight). Moved by one eighth, 16 and
27 lines no longer fit, so the check can tell.

- **Linux's words don't centre a picture.** The right place for an output pixel's
  middle is `(k + 1/2) * step - 1/2`. At 2x that is a start of -0.25; Linux's
  gives 0 across and +0.5 down: a quarter and three quarters of a source pixel
  off. That is a shift, not a blur.
- **The best start for each scale, the rounding counted in:** 0 to 0.054 of a
  source pixel off on average (`places.py` prints the words). Down, a start
  under 0 needs the source given one line earlier, as `SVCTRL` drops whole
  pixels. That is worked out, not run.
- **What it is worth, computed on four photographs** shrunk and enlarged again
  with the chip's own rule, ours against Linux's words and table:

| Enlarged | Across, both changes | Down, both changes | Of it the table alone, across | down |
|---|---|---|---|---|
| 1:2 | +1.3 to +3.0 dB | +7.4 to +8.9 | +0.1 to +0.3 | +0.3 to +0.6 |
| 2:3 | +0.1 to +0.5 | +6.4 to +7.6 | +0.2 to +0.5 | +0.5 to +0.9 |
| 3:4 | +0.8 to +1.7 | +7.1 to +9.2 | +0.3 to +0.6 | +0.3 to +1.1 |
| 4:5 | +0.5 to +1.2 | +5.7 to +7.3 | +0.2 to +0.5 | +0.4 to +1.1 |
| 8:9 | +1.0 to +2.3 | +5.1 to +6.9 | +0.1 to +0.2 | +0.4 to +1.1 |

  Most of it is the shift put right, which the eye sees only beside something
  the picture must line up with. In sharpness the gain is the table's: small.
- **The 1:2 row uses this tool's own table for 1:2;** the driver has another for
  that scale, fitted to game frames (`FIT_2X_H`, `FIT_2X_V`), not compared here.
- **Not proven yet:** a picture shown with our words on the X51v. The driver still
  loads Linux's, so the three values stay owed.

## Small triangles at Half-Life's clock

Frames wrong of 20, and the most wrong pixels in one frame:

| 2,000 small triangles | OS's clock | 125.67 / 2 | 125.67 / 1 | the same, CPU off the 2700G's memory | 117.00 / 1 | the same, CPU off |
|---|---|---|---|---|---|---|
| shaded | 0 | 0 | 20 (40) | 20 (10) | 20 (19) | 14 (4) |
| flat | 0 | 0 | 20 (30) | 20 (18) | 20 (19) | 16 (3) |
| textured | 0 | 0 | 19 (8) | 11 (2) | 15 (4) | 0 |
| textured and shaded | 0 | 0 | 20 (9) | 12 (2) | 18 (3) | 1 (2) |

- **Correction: my prediction was wrong.** I expected smooth shading off by one
  step and flat and textured right. All four kinds are wrong, and in whole
  colours: of 2,114 wrong pixels 4 were a shade off. The places move from
  frame to frame.
- **The CPU's traffic is part of the cause, not all.** With the CPU off the
  2700G's memory while it draws, wrong pixels fall 2 to 17 times, and at 117.00 / 1
  textured has none in 20 frames. Flat and shaded still have some.
- **For Half-Life:** this is a screen of 2,000 small triangles, not its own frame.
  How many wrong pixels a game frame has at this clock is not measured. R1220.
- **The times,** shaded: 8,656 us at the OS's clock, 5,260 at 125.67 / 1.
- **Dell's `0x85C` bits 0 and 6:** the log now names the 104 pixels of the tiny
  triangles that differ: 103 black in Dell's and lit without either bit, one of
  another color, the same picture for both.
  Which is right is still not known. **2026-12-27, worked out from the triangles'
  corners: Dell's is wrong,** 101 of the 104 pixels lie in a triangle
  (docs/hw/2700g.md, "Small triangles"); ours has bit 6 off since.

## The microphone

| Boost | Note | Hiss | Note over hiss (its five turns) | Loudest of 32,768 |
|---|---|---|---|---|
| +0 dB | 0.9 | 1.5 | 0.60 (0.42 to 0.64) | 34 |
| +13 dB | 4.2 | 6.2 | 0.66 (0.46 to 0.68) | 171 |
| +20 dB | 9.6 | 13.9 | 0.67 (0.44 to 0.70) | 278 |
| +29 dB | 26.6 | 39.2 | 0.68 (0.65 to 0.70) | 2,719 |

- Note and hiss rise together, so past +13 dB a boost buys no clearer sound here;
  the turns spread wider than the four differ. +29 dB lost nothing either.
- **Quality is not judged:** the PC runs beside the Axim and can't be quieter,
  so the hiss may be its fan. A loud voice, which could clip at +29 dB, was not
  tried. Dell's +29 dB stays owed.
- The codec answered at once 3 of 3, no word refused.

## rp-blend's lines

```
P10R 8 of 8 holes read their colours; each line: the source place in hundredths of a pixel at output pixels 24.. (across) or 152.. (down)
P10R 240x320 to 480x640 across place 20000400: 11.96 12.45 12.98 13.43 13.96 14.45 14.98 15.43
P10R 240x320 to 480x640 across place 1E000400: 11.75 12.24 12.69 13.27 13.68 14.25 14.70 15.27
P10R 240x320 to 480x640 across place 22000400: 12.24 12.69 13.27 13.68 14.25 14.70 15.27 15.68
P10R 240x320 to 480x640 down place 04000400: 76.45 76.98 77.43 77.96 78.45 78.98 79.43 79.97
P10R 240x320 to 480x640 down place 00000000: 75.96 76.45 76.98 77.43 77.96 78.45 78.98 79.43
P10R 240x320 to 480x640 down place 08000800: 75.96 76.45 76.98 77.43 77.96 78.45 78.98 79.43
P10R 240x320 to 480x640 down place 00000400: 76.45 76.98 77.43 77.96 78.45 78.98 79.43 79.97
P10R 240x320 to 480x640 down place 04000000: 75.96 76.45 76.98 77.43 77.96 78.45 78.98 79.43
P10R 240x320 to 480x640 down place 02000200: 76.20 76.69 77.27 77.68 78.21 78.70 79.23 79.68
P10R 240x320 to 480x640 across weights Linux 04000400: 0 0 0 154 254 154 0 0
P10R 240x320 to 480x640 across weights ours 04000400: 3 0 0 155 255 155 0 0
P10R 240x320 to 480x640 down weights Linux 04000400: 0 0 135 254 135 0 0 0
P10R 240x320 to 480x640 down weights ours 04000400: 0 0 154 255 154 0 0 0
P10R 320x400 to 480x600 across place 20000555: 15.84 16.65 17.27 17.84 18.66 19.27 19.84 20.62
P10R 320x400 to 480x600 across place 1E000555: 15.63 16.24 16.98 17.63 18.25 18.98 19.64 20.25
P10R 320x400 to 480x600 across place 22000555: 16.12 16.82 17.43 18.13 18.82 19.43 20.13 20.82
P10R 320x400 to 480x600 down place 04000400: 101.69 102.35 103.13 103.70 104.35 105.13 105.70 106.36
P10R 320x400 to 480x600 down place 00000000: 101.20 101.82 102.59 103.21 103.78 104.60 105.21 105.82
P10R 320x400 to 480x600 down place 08000800: 101.20 101.82 102.59 103.21 103.78 104.60 105.21 105.82
P10R 320x400 to 480x600 down place 00000400: 101.69 102.35 103.13 103.70 104.35 105.13 105.70 106.36
P10R 320x400 to 480x600 down place 04000000: 101.20 101.82 102.59 103.21 103.78 104.60 105.21 105.82
P10R 320x400 to 480x600 down place 02000200: 101.45 102.10 102.84 103.45 104.11 104.80 105.46 106.11
P10R 320x400 to 480x600 across weights Linux 04000400: 3 0 67 246 111 0 0 8
P10R 320x400 to 480x600 across weights ours 04000400: 8 0 55 255 107 0 0 8
P10R 320x400 to 480x600 down weights Linux 04000400: 0 91 243 51 0 0 0 0
P10R 320x400 to 480x600 down weights ours 04000400: 0 103 255 55 0 0 0 0
P10R 360x480 to 480x640 across place 20000600: 17.96 18.69 19.43 20.25 20.98 21.68 22.46 23.27
P10R 360x480 to 480x640 across place 1E000600: 17.75 18.45 19.27 19.96 20.70 21.43 22.25 22.99
P10R 360x480 to 480x640 across place 22000600: 18.24 18.98 19.68 20.45 21.27 21.97 22.70 23.44
P10R 360x480 to 480x640 down place 04000400: 114.45 115.27 115.96 116.70 117.43 118.21 118.99 119.68
P10R 360x480 to 480x640 down place 00000000: 113.96 114.69 115.43 116.21 116.98 117.68 118.46 119.27
P10R 360x480 to 480x640 down place 08000800: 113.96 114.69 115.43 116.21 116.98 117.68 118.46 119.27
P10R 360x480 to 480x640 down place 00000400: 114.45 115.27 115.96 116.70 117.43 118.21 118.99 119.68
P10R 360x480 to 480x640 down place 04000000: 113.96 114.69 115.43 116.21 116.98 117.68 118.46 119.27
P10R 360x480 to 480x640 down place 02000200: 114.20 114.98 115.68 116.45 117.23 117.97 118.70 119.44
P10R 360x480 to 480x640 across weights Linux 04000400: 0 0 154 226 0 0 8 0
P10R 360x480 to 480x640 across weights ours 04000400: 3 0 152 243 0 0 8 0
P10R 360x480 to 480x640 down weights Linux 04000400: 0 51 254 51 0 0 0 0
P10R 360x480 to 480x640 down weights ours 04000400: 0 59 255 59 0 0 0 0
P10R 480x640 to 360x480 across place 20000AAA: 31.84 33.27 34.66 35.84 37.27 38.62 39.81 40.38
P10R 480x640 to 360x480 across place 1E000AAA: 31.63 32.98 34.25 35.64 36.99 38.30 39.69 40.38
P10R 480x640 to 360x480 across place 22000AAA: 32.12 33.43 34.82 36.13 37.44 38.79 40.06 40.38
P10R 480x640 to 360x480 down place 04000400: 202.98 204.37 205.68 206.99 208.34 209.73 210.38 210.38
P10R 480x640 to 360x480 down place 00000000: 202.45 203.84 205.23 206.46 207.85 209.24 210.22 210.38
P10R 480x640 to 360x480 down place 08000800: 202.45 203.84 205.23 206.46 207.85 209.24 210.22 210.38
P10R 480x640 to 360x480 down place 00000400: 202.98 204.37 205.68 206.99 208.34 209.73 210.38 210.38
P10R 480x640 to 360x480 down place 04000000: 202.45 203.84 205.23 206.46 207.85 209.24 210.22 210.38
P10R 480x640 to 360x480 down place 02000200: 202.69 204.13 205.43 206.70 208.13 209.48 210.30 210.38
P10R 480x640 to 360x480 across weights Linux 04000400: 3 67 111 0 0 0 0 0
P10R 480x640 to 360x480 across weights ours 04000400: 8 55 107 0 0 0 0 0
P10R 480x640 to 360x480 down weights Linux 04000400: 0 179 0 0 0 0 0 0
P10R 480x640 to 360x480 down weights ours 04000400: 0 203 0 0 0 0 0 0
RETROPANE-BLEND-PHASE: DONE - every hole read its colours
```

## rp-tabench's lines (cut at 420 characters)

```
SPOT small triangles: the picture to hold to 90095c61, twice the same
SPOT small triangles at the OS's clock: 0 of 20 frames wrong, 0 never drawn, 8656 us
SPOT control: one pixel changed by hand, 1 counted: seen
SPOT small triangles at 125.67 / 2: 0 of 20 frames wrong, 0 never drawn, 10292 us
SPOT small triangles at Half-Life's clock, 125.67 / 1: 20 of 20 frames WRONG (by the two list memories [10, 10]), 0 never drawn, 5260 us; 550 pixels in all, 40 at most; 0 a shade off, 0 read differently again; 498 places, 0 of them every time; the first 350,30 0000 came 3ae8
SPOT small triangles at Half-Life's clock, 125.67 / 1: the last frame's 34 wrong pixels read at Windows Mobile's clock: 34 wrong (clock back true): DRAWN WRONG
SPOT: the same again, the CPU off the 2700G's memory while it draws
SPOT small triangles at Half-Life's clock, 125.67 / 1: 20 of 20 frames WRONG (by the two list memories [10, 10]), 0 never drawn, 5160 us; 105 pixels in all, 10 at most; 0 a shade off, 0 read differently again; 90 places, 0 of them every time; the first 58,78 ad33 came 9eaa
SPOT small triangles at Half-Life's clock, 125.67 / 1: the last frame's 6 wrong pixels read at Windows Mobile's clock: 6 wrong (clock back true): DRAWN WRONG
SPOT small triangles at 117.00 / 1: 20 of 20 frames WRONG (by the two list memories [10, 10]), 0 never drawn, 5560 us; 243 pixels in all, 19 at most; 0 a shade off, 0 read differently again; 236 places, 0 of them every time; the first 335,31 8d14 came 0000
SPOT small triangles at 117.00 / 1: the last frame's 11 wrong pixels read at Windows Mobile's clock: 11 wrong (clock back true): DRAWN WRONG
SPOT: the same again, the CPU off the 2700G's memory while it draws
SPOT small triangles at 117.00 / 1: 14 of 20 frames WRONG (by the two list memories [8, 6]), 0 never drawn, 5540 us; 20 pixels in all, 4 at most; 0 a shade off, 0 read differently again; 18 places, 0 of them every time; the first 112,558 0000 came 2ca8
SPOT small triangles at 117.00 / 1: the last frame's 1 wrong pixels read at Windows Mobile's clock: 1 wrong (clock back true): DRAWN WRONG
SPOT small flat triangles: the picture to hold to 9fc2109f, twice the same
SPOT small flat triangles at the OS's clock: 0 of 20 frames wrong, 0 never drawn, 8656 us
SPOT small flat triangles at 125.67 / 2: 0 of 20 frames wrong, 0 never drawn, 10292 us
SPOT small flat triangles at Half-Life's clock, 125.67 / 1: 20 of 20 frames WRONG (by the two list memories [10, 10]), 0 never drawn, 5228 us; 441 pixels in all, 30 at most; 0 a shade off, 0 read differently again; 405 places, 0 of them every time; the first 206,27 d74a came 0000
SPOT small flat triangles at Half-Life's clock, 125.67 / 1: the last frame's 23 wrong pixels read at Windows Mobile's clock: 23 wrong (clock back true): DRAWN WRONG
SPOT: the same again, the CPU off the 2700G's memory while it draws
SPOT small flat triangles at Half-Life's clock, 125.67 / 1: 20 of 20 frames WRONG (by the two list memories [10, 10]), 0 never drawn, 5168 us; 191 pixels in all, 18 at most; 0 a shade off, 0 read differently again; 167 places, 0 of them every time; the first 72,15 c26c came 0000
SPOT small flat triangles at Half-Life's clock, 125.67 / 1: the last frame's 10 wrong pixels read at Windows Mobile's clock: 10 wrong (clock back true): DRAWN WRONG
SPOT small flat triangles at 117.00 / 1: 20 of 20 frames WRONG (by the two list memories [10, 10]), 0 never drawn, 5552 us; 288 pixels in all, 19 at most; 0 a shade off, 0 read differently again; 271 places, 0 of them every time; the first 366,39 0000 came 3f23
SPOT small flat triangles at 117.00 / 1: the last frame's 19 wrong pixels read at Windows Mobile's clock: 19 wrong (clock back true): DRAWN WRONG
SPOT: the same again, the CPU off the 2700G's memory while it draws
SPOT small flat triangles at 117.00 / 1: 16 of 20 frames WRONG (by the two list memories [6, 10]), 0 never drawn, 5540 us; 25 pixels in all, 3 at most; 0 a shade off, 0 read differently again; 24 places, 0 of them every time; the first 58,75 e7a2 came d24e
SPOT small flat triangles at 117.00 / 1: the last frame's 2 wrong pixels read at Windows Mobile's clock: 2 wrong (clock back true): DRAWN WRONG
SPOT small textured triangles: the picture to hold to 4ca4a2b4, twice the same
SPOT small textured triangles at the OS's clock: 0 of 20 frames wrong, 0 never drawn, 10104 us
SPOT small textured triangles at 125.67 / 2: 0 of 20 frames wrong, 0 never drawn, 11984 us
SPOT small textured triangles at Half-Life's clock, 125.67 / 1: 19 of 20 frames WRONG (by the two list memories [10, 9]), 0 never drawn, 6812 us; 77 pixels in all, 8 at most; 3 a shade off, 0 read differently again; 72 places, 0 of them every time; the first 262,109 8545 came 0000
SPOT small textured triangles at Half-Life's clock, 125.67 / 1: the last frame's 5 wrong pixels read at Windows Mobile's clock: 5 wrong (clock back true): DRAWN WRONG
SPOT: the same again, the CPU off the 2700G's memory while it draws
SPOT small textured triangles at Half-Life's clock, 125.67 / 1: 11 of 20 frames WRONG (by the two list memories [5, 6]), 0 never drawn, 6660 us; 13 pixels in all, 2 at most; 1 a shade off, 0 read differently again; 13 places, 0 of them every time; the first 364,364 b1f1 came 0000
SPOT small textured triangles at 117.00 / 1: 15 of 20 frames WRONG (by the two list memories [7, 8]), 0 never drawn, 7132 us; 28 pixels in all, 4 at most; 0 a shade off, 0 read differently again; 28 places, 0 of them every time; the first 54,28 0000 came 1900
SPOT small textured triangles at 117.00 / 1: the last frame's 2 wrong pixels read at Windows Mobile's clock: 2 wrong (clock back true): DRAWN WRONG
SPOT: the same again, the CPU off the 2700G's memory while it draws
SPOT small textured triangles at 117.00 / 1: 0 of 20 frames wrong, 0 never drawn, 7020 us
SPOT small textured, shaded triangles: the picture to hold to 743ff303, twice the same
SPOT small textured, shaded triangles at the OS's clock: 0 of 20 frames wrong, 0 never drawn, 10112 us
SPOT small textured, shaded triangles at 125.67 / 2: 0 of 20 frames wrong, 0 never drawn, 11984 us
SPOT small textured, shaded triangles at Half-Life's clock, 125.67 / 1: 20 of 20 frames WRONG (by the two list memories [10, 10]), 0 never drawn, 6812 us; 80 pixels in all, 9 at most; 0 a shade off, 0 read differently again; 72 places, 0 of them every time; the first 53,25 0000 came 0880
SPOT small textured, shaded triangles at Half-Life's clock, 125.67 / 1: the last frame's 4 wrong pixels read at Windows Mobile's clock: 4 wrong (clock back true): DRAWN WRONG
SPOT: the same again, the CPU off the 2700G's memory while it draws
SPOT small textured, shaded triangles at Half-Life's clock, 125.67 / 1: 12 of 20 frames WRONG (by the two list memories [7, 5]), 0 never drawn, 6648 us; 16 pixels in all, 2 at most; 0 a shade off, 0 read differently again; 15 places, 0 of them every time; the first 354,298 a086 came 0000
SPOT small textured, shaded triangles at 117.00 / 1: 18 of 20 frames WRONG (by the two list memories [10, 8]), 0 never drawn, 7132 us; 35 pixels in all, 3 at most; 0 a shade off, 0 read differently again; 33 places, 0 of them every time; the first 102,31 0840 came 0000
SPOT small textured, shaded triangles at 117.00 / 1: the last frame's 3 wrong pixels read at Windows Mobile's clock: 3 wrong (clock back true): DRAWN WRONG
SPOT: the same again, the CPU off the 2700G's memory while it draws
SPOT small textured, shaded triangles at 117.00 / 1: 1 of 20 frames WRONG (by the two list memories [0, 1]), 0 never drawn, 7008 us; 2 pixels in all, 2 at most; 0 a shade off, 0 read differently again; 2 places, 2 of them every time; the first 353,298 9886 came 0000
SPOT tiny triangles, Dell's: 527be965
SPOT tiny triangles, 0x85C without bit 0: ad3359c5, unlike Dell's at (place across + 480 x down, Dell's colour, this one, hex): 6c2:0:e490 80f:0:d650 e44:0:a710 1c73:0:dd30 1cfe:0:9df0 1ede:0:9df0 2075:0:fe30 229d:0:fcd0 2a56:0:e6b0 2d79:0:a770 2ff5:0:b670 4074:0:ecb0 6be6:0:cf50 7591:0:dd50 8fc9:0:8e90 9523:0:feb0 a03b:0:e510 a0f4:0:ad10 a21b:0:e510 b095:0:9ed0 b263:0:ceb0 c0ff:0:8c10 c100:0:8c10 ceae:0:ddb0 d6a4:0:
SPOT tiny triangles, 0x85C without bit 6: ad3359c5, unlike Dell's at (place across + 480 x down, Dell's colour, this one, hex): 6c2:0:e490 80f:0:d650 e44:0:a710 1c73:0:dd30 1cfe:0:9df0 1ede:0:9df0 2075:0:fe30 229d:0:fcd0 2a56:0:e6b0 2d79:0:a770 2ff5:0:b670 4074:0:ecb0 6be6:0:cf50 7591:0:dd50 8fc9:0:8e90 9523:0:feb0 a03b:0:e510 a0f4:0:ad10 a21b:0:e510 b095:0:9ed0 b263:0:ceb0 c0ff:0:8c10 c100:0:8c10 ceae:0:ddb0 d6a4:0:
SPOT: 16 of 16 settings asked, 8 right in every frame
RETROPANE-TABENCH: DONE - ANSWERED
```

## rp-tone's lines

```
clock 1000 us before the first word: 3 of 3 answered at once, 0 words refused, the set-up taken 3 of 3
boost +0 dB: note 0.9, that pitch in the quiet 0.0, hiss 1.5, note over hiss 60 hundredths (its turns [42, 50, 60, 64, 64]), loudest 34 of 32768, HEARD, set true
boost +13 dB: note 4.2, that pitch in the quiet 0.0, hiss 6.2, note over hiss 66 hundredths (its turns [46, 68, 66, 67, 66]), loudest 171 of 32768, HEARD, set true
boost +20 dB: note 9.6, that pitch in the quiet 0.0, hiss 13.9, note over hiss 67 hundredths (its turns [44, 70, 66, 67, 70]), loudest 278 of 32768, HEARD, set true
boost +29 dB: note 26.6, that pitch in the quiet 0.2, hiss 39.2, note over hiss 68 hundredths (its turns [65, 69, 68, 70, 67]), loudest 2719 of 32768, HEARD, set true
RETROPANE-TONE-MIC: DONE - 4 of 4 boosts recorded whole, the note heard at 4
```
