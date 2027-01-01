# The panel's 8-color mode, whole and the right way up (2026-12-30)

Image `word1-5a8795356.bin` (sha256 `8426ba19873d8bd6`), out of the dock, after
`emu-colors8` passed on the same file. Log `rp-word1-20261230.txt` in `local/`.
All 16 turns ran, and the panel went off and on at the end.

**Seen on the X51v by the owner: "8 COLORS" shows on pictures 2 and 6**, register
0 at `0D` and `1D`. So:

| Bit of register 0 | |
|---|---|
| 0 | size: 1 the whole picture, 0 half the resolution |
| 1 | colors: 1 all of them, 0 the panel's 8 |
| 2, 3 | 1 the usual way round, 0 turned over |
| 4 | no difference seen |

The whole run was filmed (142 s), and the film agrees: `0F` and `1F` look the same
as the untouched picture, smooth ramps; `0D` and `1D` show flat blocks and the
words in white, whole and the right way up, each time they came round; `0E` is
garbled; `0C` is the 8 colors at half the size. After the panel's off and on the
usual standby clock is there, right.

**No saving shown.** `0F` 372 mA and `0D` 404, 6 readings each; one reading each:
untouched 542, `0E` 553, `0C` 537, `1F` 353, `1D` 357. The first five turns ended
about 60 s after the start, before the page came to rest, and drew some 180 mA
more. `0F` and `0D` both had a turn in that part, the readings were kept as one
sum, and how many of each fell there is not known. So 372 and 404 can't be
compared. `1F` and `1D`, both at rest, differ by 4 mA the wrong way, on one
reading each.

Next: the two by turns from 75 s on, in the order F D D F, on a black clock page
and on the color bars, a low light, each turn's reading kept by itself.
