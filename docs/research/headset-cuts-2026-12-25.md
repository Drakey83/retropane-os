# The headset's cuts: every one the X51v logged, and why (2026-12-25)

For R850, R909, R916, R866, R937, R673 (music) and R699, R729, R949
(Half-Life). Read from the X51v's card logs, today-0171 to today-0266.
**Nothing here is called fixed:** the changes are tested on the PC only
until an X51v log shows no cuts and the user has heard it.

## The causes

| | Cause | Evidence | Change |
|---|---|---|---|
| A1 | **No sound ready, read as the radio's fault.** A station or song with nothing decoded was counted as the headset falling behind: the quality dropped to its floor, the pairing learned that floor, Wi-Fi's wake moved, then up to 1 s was sent at once | today-0248 at 199 s and 569 s (3,384 passes with no samples, 0 with the radio full), 0264, 0265, 0266 | `rp_player::pace`: what the headset has already played as silence is not owed; each gap is counted once under its cause; only the air's gaps steer the level and Wi-Fi |
| A2 | **The PS4 controller takes the air.** Its full report came as 4 one-slot pieces, 30 to 50 reports a second, so about 130 exchanges a second beside the headset's 49; the headset freed 44 to 48 pieces a second where the lowest level needs 49.2 | today-0244 from 183 s: up to 1,007 ms behind at bitpool 17 | the controller asked for a slower report under music (`padover::beside_sound_ms`), three-slot packets asked on its link, and a level of 15 (45.9 pieces a second) under the floor while the air is that short |
| A3 | **The start's measure could read low.** The loop alone fed it, 240 ms between passes as a page opened | today-0248 at 30 s; likely, **not proven** | the sound thread feeds it too, and the log says what it measured |
| A4 | **Wi-Fi on the air** | today-0171 to 0189: 68 spells without the controller, up to 998 ms | changed in earlier kits (Wi-Fi's doze under music, combo mode, Spotify in bursts). No spell put down to the air with Wi-Fi on and no controller lasted in 0240 to 0266: two single lines of 150 ms, inside the headset's 200 |
| A5 | **A slow rhythm after the headset reconnects, no controller, Wi-Fi off** | 0224 (930 ms), 0226 (974 ms), 0244 at 165 s (633 ms) | **cause not known, no fix.** The hopping map was down to 20 to 36 channels. The level of 15 may cover it; the new counters will tell (R1201) |
| B1 | **Slow frames sent as silence.** The game mixes about 35 ms ahead; after a longer frame the headset's encoder read past the mix, though the headset itself held 200 ms | today-0248: 26 late and 14 dry in the first 60 s with only 5 packets dropped; about 2.5 s of the 60 was silence nobody asked for | the encoder reads only what the game has written, and catches up when the game writes again |
| B2 | **A level's load sent as a backlog.** Everything owed was encoded, filled the 32-packet hold, then dropped one packet at a time | today-0165: 2,973 ms, 277 dropped; today-0248: 635 ms, 5 dropped | past 200 ms the time is not owed: one cut for the load |
| B3 | **The game's lowest quality saved nothing:** bitpool 19 costs the radio what 20 does | 57.4 pieces a second against 49.2 at 17 | the game's floor is now 15; its controller is asked for 32 ms reports if they come in pieces |

A stall of the game longer than 200 ms (a level's load) is still one gap:
the game writes no sound then, so no sender can fill it.

## Measured on the PC, the old code against the new

`ports/sys/src/headset/tests.rs`, the same three games run on both. Host
tests, **not X51v results.**

| Game | Old | New |
|---|---|---|
| A 130 ms frame each second (0248's), 22 s | 21 late, 1 dry | 0 late, 0 dry, no cut |
| A level's load of 2,973 ms | 63 packets dropped, hold full at 32 | 0 dropped, 9 held at most, 1 cut |
| Two loads of 9 s (worse than any log) | 502 dropped | 0 dropped, 2 cuts |
| The radio stuck for 1.5 s (worse than any log) | 24 dropped, hold full | 0 dropped, 1 cut |

Vendor findings, not the answer: Dell sends TI's coexistence script only
with Wi-Fi on; Linux asks the controller for a report every 4 ms whatever
else is on the air; both owe the headset the whole of any wait.

## What the next log says by itself

- `music: cuts so far:` each 10 s, and `music: song N's cuts at the headset:`
  at its end: how many, by cause (the air, no sound ready, nobody sent), the
  longest of each. A cut is a gap 40 ms or more past what the headset holds.
- `bluetooth: the headset measured at the start:` pieces, ms, bitpool.
- `bluetooth: the controller beside the music:` reports, pieces each, the
  interval asked for.
- `sound: the headset's cuts:` the same for Half-Life.

## Kit 21: the radio, chopping a little (today-0291, 2026-12-26)

A station to the A50 from 1,109 to 1,890 s, bitpool 17 throughout, no
controller logged. Read from the log; the changes are tested on the PC only.

| | Finding | Evidence | Change |
|---|---|---|---|
| C1 | **Wi-Fi's power save is not the direct cause** | off at 1,109.6 s, `doze false` on every line after | none |
| C2 | **The air was short in five spells, 1,325 to 1,524 s, in the dock**: up to 1,011 ms | "radio full" climbs, "no samples" stands still; 40 to 42 pieces a second in the worst ten seconds, under the 45.9 that even level 15 needs; 20 to 22 channels | **none yet: why the air was short is not in the log (R1207)** |
| C3 | **Out of the dock the station had little or nothing in hand**: likely, **not proven** | passes with no samples 1,544 to 8,228 with one line of 158 ms; gaps under 150 ms were not logged, nor what was in hand | three short gaps in 10 s now fill the cushion again, a pause ends with the cushion in hand, and the log says every gap and the ms in hand each 10 s |
| C4 | **Level 17 could not climb** | "room 490" at 17 is 17's own 49.2 pieces a second: a radio kept full by sound sent early read as a link at its limit, and nine tenths of it allows 17 again. At 26 the same link carried 62 to 64. The room was measured once, at the connection | a clean play never lowers the level, and a play that starts five minutes or more after the last measure measures again |

The half second of silence runs only where there is silence already: as the
stream opens, or at Play after a pause, five minutes or more after the last.
Songs one after another, a station changed by the dial and a chime never get
it (`level::Starts` and its tests). So a level learned is taken at the next
start, not between two songs of an album.

What C3 doesn't explain: the pause at 1,438 s comes just before the dry
passes, but the station's sound keeps coming in while it is held, so a pause
alone should not empty it. What C4 leaves: one long station, or an album
played through, still ends at
the level it started at, and 62 to 64 pieces a second carry level 18, not 28.

The kept channel scores (`afh-scores.bin`, a test image's; the OS never
writes it) were read at the start and gave 36 channels. They were set aside
well before the station, which was given 56: the 20 to 24 in use there are
the radio's own choice, not the file's.

## Every spell

152 spells. The log writes a line when the music is 150 ms or more
behind, once a second at most; lines under 3 s apart are one spell. "Behind" is
counted past what the headset was sent ahead (about 200 ms), so a worst of
150 to 200 may well have been heard (corrected 2026-12-26).
Pass gap and thread late are the longest in ms (the CPU's part); full and
dry are passes that found the radio full or no samples. Logs before
today-0180 don't say what they found at a spell's first line. Wi-Fi and the
controller are as the log last said. The card's reads show only as dry
passes: no counter ties one read to one cut.

| Log | At (s) | Lasted (s) | Worst (ms) | Playing | Wi-Fi | Controller | Radio full | Dry | Pass gap | Thread late | Short of |
|---|---|---|---|---|---|---|---|---|---|---|---|
| 0240 | 199.1 | 1.0 | 150 | station | on | no | 0 | 48 | 4 | 65 | no sound ready |
| 0240 | 983.3 | 1.1 | 414 | station | on | no | 2 | 55 | 176 | 128 | no sound ready |
| 0240 | 1116.7 | 0.0 | 150 | station | on | no | 285 | 0 | 5 | 44 | the air |
| 0244 | 134.6 | 0.0 | 158 | card | off | no | 0 | 0 | 11 | 50 | the air |
| 0244 | 164.9 | 3.1 | 633 | card | off | no | 313 | 0 | 83 | 0 | the air |
| 0244 | 182.8 | 24.5 | 880 | card | off | yes | 1625 | 0 | 235 | 62 | the air |
| 0244 | 228.9 | 19.8 | 888 | card | off | yes | 920 | 0 | 40 | 3 | the air |
| 0247 | 75.7 | 0.0 | 168 | station | on | no | 0 | 0 | 39 | 43 | not told |
| 0248 | 30.4 | 1.0 | 264 | station | on | no | 12 | 21 | 240 | 47 | no sound ready |
| 0248 | 198.9 | 7.1 | 169 | station | on | no | 0 | 488 | 36 | 17 | no sound ready |
| 0248 | 568.6 | 29.3 | 311 | spotify | on | no | 0 | 3384 | 30 | 42 | no sound ready |
| 0264 | 84.6 | 1.0 | 151 | station | off | no | 0 | 88 | 2 | 9 | no sound ready |
| 0264 | 164.8 | 0.0 | 258 | station | off | no | 9 | 137 | 587 | 0 | no sound ready |
| 0265 | 459.3 | 4.1 | 764 | station | off | no | 25 | 208 | 78 | 46 | no sound ready |
| 0265 | 539.0 | 4.0 | 157 | station | off | no | 0 | 385 | 6 | 0 | no sound ready |
| 0266 | 450.0 | 2.0 | 153 | station | off | no | 0 | 127 | 6 | 71 | no sound ready |
| 0266 | 475.4 | 1.0 | 155 | station | off | no | 0 | 105 | 4 | 0 | no sound ready |
| 0266 | 483.5 | 1.0 | 205 | station | off | no | 16 | 76 | 63 | 6 | no sound ready |
| 0266 | 523.8 | 1.0 | 477 | station | off | no | 9 | 92 | 67 | 18 | no sound ready |
| 0266 | 531.2 | 1.1 | 471 | station | off | no | 19 | 82 | 84 | 3 | no sound ready |
| 0171 | 492.7 | 1.0 | 162 | card | on | no | 64 | 0 | 18 | 75 | the air |
| 0171 | 553.4 | 2.2 | 196 | card | on | no | 205 | 0 | 69 | 36 | the air |
| 0171 | 579.1 | 0.0 | 159 | card | on | no | 451 | 0 | 14 | 0 | the air |
| 0172 | 579.6 | 0.0 | 150 | card | on | no | 0 | 0 | 8 | 41 | not told |
| 0172 | 585.7 | 0.0 | 165 | card | on | no | 87 | 0 | 18 | 35 | the air |
| 0172 | 589.9 | 0.0 | 159 | card | on | no | 71 | 0 | 13 | 0 | the air |
| 0172 | 607.6 | 0.0 | 158 | card | on | no | 288 | 0 | 13 | 0 | the air |
| 0172 | 663.8 | 3.2 | 231 | card | on | no | 91 | 0 | 140 | 7 | the air |
| 0172 | 675.1 | 0.0 | 152 | card | on | no | 218 | 0 | 33 | 57 | the air |
| 0172 | 681.8 | 0.0 | 154 | card | on | no | 162 | 0 | 9 | 10 | the air |
| 0172 | 717.6 | 6.0 | 450 | station | on | no | 45 | 130 | 63 | 52 | no sound ready |
| 0173 | 95.9 | 23.3 | 827 | card | on | no | 1834 | 0 | 80 | 49 | the air |
| 0173 | 135.5 | 33.0 | 982 | station | on | no | 474 | 63 | 99 | 4 | the air |
| 0174 | 162.2 | 0.0 | 154 | card | on | no | 0 | 0 | 15 | 42 | not told |
| 0174 | 332.6 | 24.9 | 958 | station | on | no | 442 | 269 | 186 | 25 | the air |
| 0174 | 361.9 | 0.0 | 160 | station | on | no | 54 | 7 | 12 | 0 | the air |
| 0174 | 366.3 | 23.9 | 988 | station | on | no | 287 | 479 | 61 | 2 | no sound ready |
| 0174 | 394.3 | 15.5 | 936 | station | on | no | 249 | 216 | 356 | 27 | the air |
| 0175 | 110.7 | 0.0 | 154 | card | on | no | 0 | 0 | 21 | 29 | not told |
| 0175 | 119.5 | 2.2 | 303 | card | on | no | 181 | 0 | 33 | 2 | the air |
| 0175 | 126.9 | 1.2 | 161 | card | on | no | 60 | 0 | 20 | 2 | the air |
| 0175 | 158.2 | 19.4 | 994 | station | on | no | 295 | 48 | 74 | 2 | the air |
| 0175 | 184.3 | 3.0 | 345 | station | on | no | 53 | 0 | 20 | 1 | the air |
| 0176 | 32.7 | 1.0 | 221 | card | on | no | 95 | 0 | 8 | 34 | the air |
| 0176 | 52.7 | 2.8 | 161 | card | on | no | 223 | 0 | 17 | 7 | the air |
| 0176 | 62.0 | 0.0 | 160 | card | on | no | 198 | 0 | 18 | 0 | the air |
| 0176 | 109.1 | 20.8 | 841 | station | on | no | 345 | 92 | 208 | 42 | the air |
| 0178 | 330.3 | 27.9 | 855 | station | on | no | 492 | 0 | 181 | 50 | the air |
| 0178 | 373.9 | 3.1 | 321 | station | on | no | 65 | 0 | 38 | 3 | the air |
| 0178 | 380.4 | 1.2 | 165 | station | on | no | 20 | 0 | 196 | 3 | the air |
| 0178 | 411.3 | 0.0 | 151 | card | on | no | 501 | 0 | 8 | 34 | the air |
| 0178 | 446.2 | 1.0 | 256 | card | on | no | 25 | 0 | 17 | 23 | the air |
| 0178 | 493.0 | 2.0 | 187 | station | on | no | 10 | 65 | 43 | 10 | no sound ready |
| 0178 | 514.2 | 62.5 | 924 | station | on | no | 933 | 0 | 198 | 41 | the air |
| 0179 | 260.1 | 15.1 | 893 | card | on | no | 875 | 0 | 63 | 381 | the air |
| 0179 | 297.6 | 0.0 | 160 | card | on | no | 1051 | 0 | 19 | 0 | the air |
| 0179 | 301.0 | 5.3 | 304 | card | on | no | 363 | 0 | 30 | 6 | the air |
| 0179 | 311.9 | 0.0 | 159 | card | on | no | 254 | 0 | 10 | 2 | the air |
| 0179 | 316.1 | 3.2 | 265 | card | on | no | 145 | 0 | 31 | 0 | the air |
| 0179 | 370.1 | 6.5 | 295 | card | on | no | 496 | 0 | 54 | 32 | the air |
| 0179 | 414.0 | 0.0 | 160 | card | on | no | 1291 | 0 | 13 | 26 | the air |
| 0179 | 424.0 | 3.9 | 193 | card | on | no | 278 | 0 | 20 | 0 | the air |
| 0179 | 463.3 | 6.9 | 411 | card | on | no | 377 | 0 | 56 | 25 | the air |
| 0179 | 935.4 | 21.2 | 575 | station | on | no | 319 | 0 | 71 | 64 | the air |
| 0179 | 1002.7 | 21.5 | 979 | station | on | no | 581 | 0 | 66 | 38 | the air |
| 0179 | 1028.0 | 2.1 | 231 | station | on | no | 80 | 0 | 63 | 2 | the air |
| 0179 | 1033.7 | 32.4 | 946 | station | on | no | 1459 | 0 | 86 | 3 | the air |
| 0180 | 801.7 | 12.4 | 979 | card | on | no | 772 | 0 | 43 | 167 | the air |
| 0180 | 818.3 | 19.8 | 948 | card | on | no | 893 | 0 | 99 | 34 | the air |
| 0180 | 1112.8 | 39.0 | 944 | station | on | no | 931 | 0 | 245 | 39 | the air |
| 0180 | 1157.6 | 22.8 | 847 | station | on | no | 571 | 0 | 227 | 3 | the air |
| 0180 | 1187.2 | 11.5 | 640 | station | on | no | 247 | 0 | 191 | 3 | the air |
| 0180 | 1202.8 | 21.9 | 967 | station | on | no | 525 | 0 | 218 | 12 | the air |
| 0180 | 1240.4 | 0.0 | 152 | station | on | no | 299 | 0 | 10 | 3 | the air |
| 0180 | 1252.0 | 2.0 | 187 | station | on | no | 68 | 0 | 22 | 2 | the air |
| 0180 | 1258.0 | 0.0 | 154 | station | on | no | 69 | 0 | 6 | 3 | the air |
| 0180 | 1289.5 | 0.0 | 150 | station | on | no | 417 | 0 | 6 | 5 | the air |
| 0180 | 1340.9 | 14.3 | 382 | station | on | no | 326 | 0 | 179 | 3 | the air |
| 0180 | 1360.5 | 5.1 | 897 | station | on | no | 148 | 0 | 73 | 3 | the air |
| 0180 | 1370.5 | 12.7 | 907 | station | on | no | 333 | 0 | 153 | 2 | the air |
| 0181 | 568.6 | 15.5 | 804 | card | on | no | 1031 | 0 | 46 | 55 | the air |
| 0181 | 615.0 | 8.1 | 740 | station | on | no | 178 | 70 | 54 | 18 | the air |
| 0181 | 626.8 | 16.5 | 998 | station | on | no | 280 | 0 | 109 | 0 | the air |
| 0181 | 646.4 | 63.3 | 973 | station | on | no | 1668 | 0 | 171 | 9 | the air |
| 0181 | 714.0 | 0.0 | 153 | station | on | no | 109 | 0 | 5 | 3 | the air |
| 0181 | 735.5 | 7.1 | 867 | station | on | no | 171 | 0 | 97 | 3 | the air |
| 0182 | 718.9 | 0.0 | 154 | card | off | no | 0 | 0 | 16 | 71 | the air |
| 0182 | 1152.8 | 0.0 | 151 | station | on | no | 117 | 0 | 2 | 51 | the air |
| 0182 | 1159.7 | 35.1 | 932 | station | on | no | 639 | 0 | 187 | 17 | the air |
| 0182 | 1207.0 | 5.1 | 541 | station | on | no | 95 | 0 | 26 | 3 | the air |
| 0188 | 1198.6 | 17.2 | 862 | card | on | yes | 1405 | 0 | 172 | 122 | the air |
| 0188 | 1221.7 | 59.4 | 923 | card | on | yes | 4815 | 0 | 78 | 3 | the air |
| 0188 | 1284.1 | 12.8 | 767 | card | on | yes | 970 | 0 | 110 | 0 | the air |
| 0188 | 1300.2 | 9.9 | 672 | card | on | yes | 437 | 0 | 15 | 0 | the air |
| 0188 | 1316.1 | 0.0 | 151 | card | on | yes | 212 | 0 | 5 | 0 | the air |
| 0188 | 1331.2 | 4.4 | 457 | card | on | yes | 313 | 0 | 18 | 3 | the air |
| 0188 | 1475.5 | 0.0 | 154 | card | on | yes | 524 | 0 | 21 | 3 | the air |
| 0188 | 1573.9 | 3.9 | 432 | card | on | yes | 289 | 0 | 34 | 18 | the air |
| 0189 | 739.6 | 10.8 | 955 | station | on | yes | 108 | 35 | 349 | 121 | the air |
| 0189 | 784.9 | 0.0 | 156 | spotify | on | yes | 277 | 0 | 17 | 0 | the air |
| 0189 | 803.7 | 0.0 | 155 | spotify | on | yes | 118 | 0 | 10 | 0 | the air |
| 0189 | 847.9 | 0.0 | 150 | spotify | on | yes | 253 | 0 | 5 | 0 | the air |
| 0189 | 896.6 | 0.0 | 153 | spotify | on | yes | 335 | 0 | 5 | 0 | the air |
| 0189 | 907.4 | 15.4 | 432 | spotify | on | yes | 176 | 0 | 147 | 0 | the air |
| 0189 | 988.0 | 9.7 | 288 | spotify | on | yes | 94 | 0 | 30 | 0 | the air |
| 0189 | 1018.3 | 10.2 | 815 | spotify | on | yes | 144 | 0 | 88 | 0 | the air |
| 0201 | 621.3 | 3.6 | 395 | card | off | yes | 385 | 0 | 54 | 104 | the air |
| 0201 | 628.0 | 5.1 | 735 | card | off | yes | 363 | 0 | 97 | 0 | the air |
| 0201 | 655.4 | 19.3 | 475 | card | off | yes | 1002 | 0 | 21 | 4 | the air |
| 0201 | 701.7 | 29.5 | 855 | card | off | yes | 2054 | 0 | 39 | 3 | the air |
| 0208 | 118.2 | 25.3 | 907 | card | on | yes | 1999 | 0 | 59 | 46 | the air |
| 0208 | 160.9 | 26.5 | 768 | card | on | yes | 2021 | 0 | 57 | 14 | the air |
| 0216 | 82.3 | 0.0 | 156 | card | on | yes | 0 | 0 | 21 | 41 | the air |
| 0216 | 98.8 | 10.2 | 648 | card | on | yes | 942 | 0 | 70 | 0 | the air |
| 0218 | 259.8 | 0.0 | 155 | card | off | no | 0 | 0 | 5 | 81 | the air |
| 0218 | 344.2 | 3.0 | 948 | card | on | yes | 186 | 0 | 32 | 30 | the air |
| 0218 | 454.0 | 0.0 | 156 | station | on | yes | 1081 | 0 | 10 | 59 | the air |
| 0218 | 457.8 | 0.0 | 169 | station | on | yes | 80 | 0 | 46 | 0 | the air |
| 0218 | 465.2 | 39.0 | 962 | spotify | on | yes | 1231 | 0 | 109 | 2 | the air |
| 0218 | 508.8 | 6.9 | 258 | spotify | on | yes | 186 | 0 | 232 | 65 | the air |
| 0218 | 549.6 | 4.0 | 410 | spotify | on | yes | 134 | 0 | 30 | 1 | the air |
| 0218 | 566.2 | 0.0 | 156 | spotify | on | yes | 156 | 0 | 18 | 2 | the air |
| 0218 | 599.9 | 12.6 | 835 | spotify | on | yes | 401 | 647 | 77 | 2 | no sound ready |
| 0218 | 978.8 | 7.1 | 646 | spotify | on | yes | 301 | 0 | 60 | 31 | the air |
| 0218 | 1029.9 | 0.0 | 159 | spotify | on | yes | 251 | 0 | 16 | 20 | the air |
| 0218 | 1054.1 | 12.1 | 383 | spotify | on | yes | 80 | 1080 | 41 | 4 | no sound ready |
| 0218 | 1078.4 | 39.2 | 519 | spotify | on | yes | 344 | 4840 | 55 | 15 | no sound ready |
| 0218 | 1191.1 | 6.4 | 443 | spotify | on | yes | 207 | 0 | 110 | 1 | the air |
| 0220 | 2352.2 | 0.0 | 153 | station | on | yes | 0 | 0 | 9 | 110 | the air |
| 0220 | 2360.0 | 7.2 | 515 | station | on | yes | 255 | 0 | 81 | 0 | the air |
| 0220 | 2384.3 | 3.0 | 809 | spotify | on | yes | 122 | 0 | 54 | 1 | the air |
| 0220 | 2391.0 | 24.6 | 901 | spotify | on | yes | 989 | 0 | 485 | 65 | the air |
| 0220 | 2470.8 | 6.3 | 320 | card | on | yes | 189 | 0 | 16 | 55 | the air |
| 0220 | 2527.0 | 10.1 | 709 | card | on | yes | 321 | 0 | 21 | 12 | the air |
| 0221 | 1390.5 | 12.3 | 165 | card | on | yes | 1637 | 0 | 21 | 49 | the air |
| 0224 | 2362.4 | 11.1 | 930 | card | off | no | 1255 | 0 | 32 | 49 | the air |
| 0224 | 2408.9 | 3.0 | 162 | card | off | no | 351 | 0 | 34 | 3 | the air |
| 0226 | 235.9 | 23.5 | 974 | card | off | no | 3723 | 0 | 30 | 52 | the air |
| 0241 | 253.0 | 0.0 | 150 | card | on | no | 0 | 0 | 5 | 43 | the air |
| 0241 | 375.1 | 6.0 | 640 | card | on | yes | 582 | 0 | 60 | 48 | the air |
| 0241 | 393.1 | 2.2 | 196 | card | on | yes | 172 | 0 | 34 | 19 | the air |
| 0241 | 431.3 | 0.0 | 163 | card | on | yes | 705 | 0 | 21 | 0 | the air |
| 0242 | 150.9 | 0.0 | 152 | card | off | no | 0 | 0 | 22 | 59 | the air |
| 0242 | 348.5 | 0.0 | 156 | card | off | no | 602 | 0 | 10 | 2 | the air |
| 0242 | 355.7 | 7.1 | 790 | card | off | yes | 887 | 0 | 48 | 0 | the air |
| 0242 | 435.3 | 1.4 | 159 | card | off | yes | 172 | 0 | 21 | 3 | the air |
| 0242 | 439.7 | 7.4 | 938 | card | off | yes | 744 | 0 | 56 | 1 | the air |
| e6f4914a-0001 | 40.3 | 0.0 | 155 | card | on | no | 0 | 0 | 9 | 43 | not told |
| e6f4914a-0001 | 71.6 | 10.4 | 746 | station | on | no | 148 | 34 | 64 | 1 | the air |
| e6f4914a-0001 | 85.1 | 1.3 | 157 | station | on | no | 2 | 26 | 47 | 0 | no sound ready |
| e6f4914a-0001 | 89.6 | 6.3 | 268 | station | on | no | 86 | 0 | 244 | 0 | the air |
| e6f4914a-0001 | 115.4 | 16.4 | 809 | station | on | no | 244 | 202 | 156 | 1 | the air |
