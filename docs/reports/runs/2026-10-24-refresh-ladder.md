# The refresh ladder, 2026-10-24: the panel at Dell's display clock and at ours

- **Unit:** the X51v, `rp-refresh` with `RP_REFRESH_LADDER`, unattended; watched in a second run the same day.
- **Log:** `local/rp-refresh-P17.txt` (the PC's copy, whole); the lines below are copied from it.
- **What it shows:** 56.5 pictures a second at Dell's display clock (`DISPPLL` `0xEC5`), 60.5 at ours (`0xFC5`), counted the same way in one run, no display fault at either. Each figure is a count over 2 s, good to 0.5 Hz.
- **What is left:** 62.5 Hz at the panel's rated edge. The ruling (2026-10-24) keeps every unit inside the Sharp panel's rating.

```
ladder 1/4: DISPPLL EC5 Some(23562) kHz (expect 5637 centi-Hz), locked true after 1 us: 5650 5600 5650 centi-Hz, faults 00000000
ladder 3/4: DISPPLL FC5 Some(25187) kHz (expect 6026 centi-Hz), locked true after 0 us: 6050 6050 6000 centi-Hz, faults 00000000
```
