# cpldbus reads, 2026-10-24: the CPLD at each bus timing

- **Unit:** the X51v, `rp-cpldbus`, reads stepped unattended, 6,000 a step checked.
- **Log:** `local/rp-cpldbus-reads.txt` (the PC's copy, whole); the lines below are copied from it.
- **What it shows:** 215 ns a read from `RDF` 6 down, where Windows Mobile's setting takes 327; nothing shorter reads faster.

```
A0 Windows Mobile's timing: 106 clocks, 327 ns a read
A6 RDF 9 RDN 15 RRR 7: MSC2 7FF47F9C, 85 clocks, 235 ns a read (327 at Windows Mobile's), 0 wrong of 6000
A9 RDF 6 RDN 15 RRR 7: MSC2 7FF47F6C, 82 clocks, 215 ns a read (327 at Windows Mobile's), 0 wrong of 6000
A12 RDF 3 RDN 15 RRR 7: MSC2 7FF47F3C, 79 clocks, 215 ns a read (327 at Windows Mobile's), 0 wrong of 6000
```
