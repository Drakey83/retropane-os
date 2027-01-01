# The SD replay: does the way the OS writes with ever lose a piece?

R1344. Inside the whole OS, hands off, in the dock. Built with `RP_DRIVERTEST_ORDER=over`.
**Not to be loaded** until the owner has said yes to this run by name. Its emulator pass is at
the foot.

## What it asks

Twice on the X51v the same two write commands by DMA were lost, in one round of the drivers'
test (`docs/reports/runs/2026-12-28-drivers-os-3.md`). This plays that round over whole.

1. **By the processor (FIFO), the way the OS writes with: seven rounds, first.** Never tried on
   this round before. Does it lose any?
2. **By DMA, the way that lost data: two rounds, last.** The first asks the card after each
   command how many blocks it kept (ACMD22); the second doesn't, in case asking hides the fault.

One wrong byte, in any round, and nothing more is written.

## Not in it

- Every other driver, the pen's measuring step and Wi-Fi: steps of their own.
- The CF card: nothing is written to it, but the run's log if that goes there.
- A changed loader, a clock, a voltage, the built-in flash, sleep: none.

## Before it

1. The owner's yes. The X51v in the dock, under 40 C.
2. `rp-group-a.tmp`, `rp-group-b.tmp` and `rp-group-r.tmp`, left by the last run, removed by the
   loader's own `rm` (the test refuses to write while one is there). The last holds the two lost
   pieces: it is copied to the PC, SHA-256 `a101844b...`, both pieces found in the copy.
3. The drive read-only to the PC throughout.

## What it writes

Three files of its own, those three names, removed after each round that is right. If a byte is
wrong they stay, for looking at. Nothing of the owner's is opened for writing.

## How long

The round that failed took 19 s on the X51v by DMA with half of its last step done. Nine whole
ones, seven of them the slower way: 5 to 10 minutes by calculation, not measured. Then it goes
back to the loader by itself.

## What the answers mean

| Slow way | Fast way | It means |
|---|---|---|
| Every byte right | Loses pieces | The fault came back and the slow way did not show it, in as many commands as the log says. Not that it never can |
| Every byte right | Every byte right | The fault did not come back here: nothing is shown about the slow way beyond its own clean count, and the last run's 14 rounds of the order before the failing one are the next thing to add |
| A byte wrong | Not run | The way the OS writes with loses data. No kit writes with it until the cause is found |

For a wrong piece the log names its sector and whose words it holds; for each pass, its first
sector, the buffer's address and which commands were slow; for the pass that asks, which
commands the card gave another number for (the first such number too) and whether the memory changed (as the processor sees it, which
is not always what the DMA sees).

## After it

The log read, the owner's files compared with the day's backup, the drive read-only.

## Its emulator pass, 2026-12-28

Passed on the second try, rp-v0.55.0, image SHA-256
`823e5825d41718f63ab9ee7a36ba19772527d5d846d68070bea3cff02340448a`: nine rounds, 3,168 commands
and 248,832 KiB straight to the card, all 36 passes with 0 bytes wrong, home to the loader by
itself. The first try stopped in round 9 when the emulator's monitor did not answer the log's
question within 5 s (`RP_MONITOR_SECS=90` since); why it was late is not shown. The emulator's
card answers ACMD22 with its bytes reversed (R1356): the X51v's own card has yet to be asked.
