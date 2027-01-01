# What the panel's 8 colors save (2026-12-30)

Image `word2-fe60f6794.bin` (sha256 `afba0121916ee02f`), out of the dock, after
`emu-colors8` passed on the same file. Log `rp-word2-20261230.txt` in `local/`.
32 turns of 10 s from 96 s after the start, in the order all, 8, 8, all; the
light at 54 of 432 counts throughout; 2 or 3 readings a turn.

| Page | Every color (`0F`) | 8 colors (`0D`) | 8 less all, by fours | Mean |
|---|---|---|---|---|
| black, white figures | 244.9 mA | 242.1 mA | -2.0, -3.5, -5.0, -0.5 | -2.8 +- 1.0 |
| the color bars | 245.1 mA | 242.8 mA | -2.0, -5.0, 0.0, -2.5 | -2.4 +- 1.0 |

**8 colors draw about 2.6 mA less, near 1% of what the device drew then**, the
same on both pages within the spread; seven groups of eight lower, one equal.
That is well under the 8 to 17 mA guessed before. The
same device, the same run: not a comparison with Windows Mobile, which never
uses the mode.

The other 240 mA is not in the panel's colors, and most of it is no riddle:
**this image had none of the savings on** (its log has no `savings: on` line).
The same page with the light at its dimmest and no savings drew 191 to 206 mA on
2026-12-28, and 47 with every one on and the light off
([draws7](2026-12-28-draws7.md)). The rest, some 40, would be the light at 54
counts and the test's own loop (worked out, not measured).
