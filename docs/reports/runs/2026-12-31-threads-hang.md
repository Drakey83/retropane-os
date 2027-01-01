# The thread test's start stopped the X51v dead (2026-12-31)

`rp-threads-6872850c8.bin` (R1335, R1505), docked, nobody at it: the shared program that times threads
and sleeps, started by itself 15 s after RetroPane came up. **No figure. The hardware watchdog reset
the device into Dell's restore screen.** Log: `local/rp-threads-hang-20261231.txt`.

| | |
|---|---|
| The last line saved | 14,547 ms: a slow frame, the sky just set moving |
| Due next | 15,000 ms: "auto: the game test starts" |
| The soft run limit | never spoke, so the processor itself no longer took its interrupt |
| The space for saves on the card | whole, last used by an earlier program, not begun for this one |
| Game Mode's swap file | none asked for: the image was built with the CF card read only |
| Awake | the dock's link and the PC's relay (up at 14,209 ms, asking for the forecast); Wi-Fi off, Bluetooth off, USB host not built in |
| The emulator | that very build had only been built, never run, before it was loaded: a tapped build in the Classic look had passed. Since run as it goes to the X51v (the marked build `8afd182a8`): clean in the Classic look, five starts, and clean by itself in the modern one |

**What it says:** the stop lies between 14.5 s and the space's first use, in the shell or in the first
half of a game's start. **What it can't say:** which step; the lines of that half second were not on the card yet.

**Mended so far:** the log's blindness only. Each step of a game's start is now on the cards before it is
taken (`game_step`). The cause is open, and kit 23, which has the same start, waits for it.

The card's own two files (`GMHLFA.PAK`, `RPSYS/OLDPROG.TXT`) were put back after, read back the same.

## The cause, read from four runs and the code (2026-12-31, after two more)

| Run | The power savings | The cards taken back from the PC at the start | |
|---|---|---|---|
| 1, 08:28's image | on, from 8.0 s | yes | **stopped dead** |
| 2, 11:20 | off (the start after a spoiled one) | yes | clean |
| 3, 11:42 | on | no: the load command held the PC's port, so the cards were never offered | clean |
| 4, 11:47 | off | yes, 0.8 s after the link's return as in run 1 | clean |

The savings turn off clocks nothing uses, the USB host's among them (`unused.rs`). Taking the cards back
borrows that host to look unplugged (`pccards.rs` `present`), and nothing turned its clock on again. A touch
of a PXA270 unit without its clock never ends, so neither our watchdog nor a fault could speak. The PC's
reconnection just before, the earlier lead, was tried in run 4 and is not it. The same path runs whenever
the cards are offered or taken back later than 8 s into a start: **docking a running Axim would have stopped it.**

**Mended:** `rt::with_clock` lends the clock for the borrowing and takes it away after. **Proof owed:** a run
with the savings on and the cards taken back, on the X51v. The emulator can't show it: it answers for a unit
whatever its clock. Logs: `local/rp-threads-link1-20261231.txt`, `local/rp-threads-link2-20261231.txt`.

**Shown on the X51v the same day** (`2026-12-31-threads-2.md`): the savings on, the cards taken back and offered again,
the clock lent both times, no stop.
