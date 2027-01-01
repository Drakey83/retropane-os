# What a song costs the whole processor: run 1, no figure (2026-12-31)

X51v, docked, `RP_SOUND_COST` from `ec9869382`, the song at the unattended level. Log: `local/rp-sound-cost-20261231.txt`.

| Stretch of 10 s | Awake | Sleeps |
|---|---|---|
| silence, from 40 s | 40.81 % | 664 |
| the song | 17.91 % | 271 |
| silence again | 38.19 % | 176 |

**No figure:** both silences were busier than the song, so the difference says nothing of the sound driver.

- The first silence came while the start's own jobs still ran; the second as page 0 was made again after the song's card
  left Today. Left alone for minutes, the loop rests 89 to 96 % (other runs' "loop at rest" lines).
- **The test was at fault.** It now begins at 60 s and counts each phase until two stretches in a row agree within 0.30 %,
  twelve at most, or says it has no figure; the song plays over and over meanwhile.
- `sound.cpu` stays as it was, not the same test as Dell's.

## Run 2, the corrected test: a song costs 5.79 % of the processor (14:22, `7c743be99`, `c7264649276d123c`)

X51v, docked, the core at 624 MHz, page 0 still, the savings on, no fault. Log: `local/rp-sound-cost2-20261231.txt`.

| Stretch of 10 s | Awake | Sleeps |
|---|---|---|
| silence, the two that agree | 11.94, **11.95 %** | 206, 207 |
| the song, the two that agree | 17.80, **17.82 %** | 223, 223 |
| silence again, the two that agree | 12.25, **11.95 %** | 207, 207 |

- **Song less silence: 5.79 % (`BENCH sound_cpu_whole 5.79 %`, both silences averaged), against the 1.3 % an idle counter lost under Dell's driver.** Ours has more in it: the song
  read off the SD card (129 reads in 10 s) and the player, where Dell's stream lay in memory. So it is not yet the same
  test, but the driver may not be called ahead on it either. Our mixer alone is 1.10 % of the 5.79.
- **Next:** the same stream from memory, as Dell's was, then the reads and the player each by themselves.
- **A still, silent page is awake 12 % of the time**, 207 wakes in 10 s of 5.8 ms each. The minute's own line says who asked:
  the look 663 times, work ahead 487, the PC's answer 40. The picture itself was at rest. The look comes 20 times a second only
  while the PC is heard over the cable (or music plays, or a radio is on); left alone on battery it is seldom (`naps.rs`),
  so this is the docked figure. A pass of 5.8 ms is long wherever it comes, music and radios included: what is in it is next.

## Run 3, the ring filled whole at once and the loop asleep between: 3.98 % (18:56, `90d4f1f6c`)

X51v, docked, 41.9 C, nobody there, 5 % volume, 0 faults, 0 bytes of the log dropped. Log: `local/rp-sound-cost4-20261231.txt`.

| Stretch of 10 s | Run 2 | Now |
|---|---|---|
| silence, the last before the song | 11.95 % | 2.66, **2.38 %** |
| the song | 17.82 % | 6.53, **6.29 %** |
| silence again | 11.95 % | 2.35, **2.35 %** |

- **Song less silence: 3.98 % (`BENCH sound_cpu_whole 3.98 %`), 5.79 before; Windows Mobile's driver 1.3 %**, its stream from
  memory with no card read and no player. Still not the same test, and still not ahead.
- **A still, silent page is awake 2.4 % of the time, not 12** (138 sleeps in 10 s, 207 before).
- The song: 0 passes waited on the card, 0 ms behind, 0 frames skipped.
- **The card's reads did not rest** (`sd: its reads rested 0 times, 0 ms`): built for this run (R1507) and never taken, so its
  gain is still owed, and why it was not taken comes first.
