# Which 2700G interrupts are needed: rp-mbx3d run 24, 2026-10-15

- **Unit:** the X51v, `rp-mbx3d` version 24, step T10.
- **Log:** `local/rp-mbx3d-run24.txt` (the PC's copy, whole); the lines below are copied from it.
- **What it shows:** a finished render reaches the processor with only bits 15 and 2 of `MINTENABLE` on (`0x8004`). Dell's `0x800F` also lets the display's three through, each of them a wake for nothing.

```
T10 MINTENABLE 0x800f, 0x130 0x8004: done at Some(12492) us; GPIO85 1 -> 1 (changed at None us), 1 after the clear; edges 1 (first at Some(12492) us)
T10 MINTENABLE 0x8004, 0x130 0x8004: done at Some(12484) us; GPIO85 1 -> 1 (changed at None us), 1 after the clear; edges 1 (first at Some(12484) us)
```
