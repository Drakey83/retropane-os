# The SD write order: one run that proves the mend, or doesn't

R1344. Inside the whole OS, hands off, in the dock. Built with `RP_DRIVERTEST_ORDER=both` (a spare card)
or `=new` (the new order alone, the card); in the emulator (2026-12-28) the new order alone and a card
without the mark passed, home to the loader too. Both orders: 1,024 writes each way, none wrong, every
check of them passed; then the check failed on its way home, tapping Start in the middle of a round's
writes. It now ends once the rounds are checked, and that ending has not been run yet. The 31 rounds were
never all written there: four are. **Not to be loaded** until that run has passed and everything under
"Before it" is true. The build for the card has no old order in it. The other writes nothing to a card
without a file `SPARE.TXT` that says.

## What it asks

Two of 1,376 write commands by DMA were lost on the X51v (runs 1 and 2 of 2026-12-28).
Our driver let the DMA run before the card had answered the command; Dell's and Linux's
wait for the answer (docs/hw/sd.md). Is that why, and does waiting end it?

## Not in it (first, so nobody looks for it)

- Every other driver, the ordinary files' round and Wi-Fi: their own run, after this one.
- The CF card: nothing is written to it but the run's log.
- The loader's own writes. It has the same driver; a changed loader is a separate yes.
- Speed, but for a line of it: the fuller reading of a run costs time Dell's test doesn't have.

## Which card

The old order is known to lose data, so it is **never run on the card**.

| Card | What runs | It can show |
|---|---|---|
| A spare SD card with nothing of the on it | Old and new in turns, 62 passes each | Whether the order is the cause, and whether the mend ends it |
| The card | The new order alone, 62 passes | Only that the new order loses nothing there. Not the cause |

**What another card changes.** The loss may hang on the card's own timing: how soon it answers the
command, how long it stays busy. The 2 in 1,376 is the card's rate, so the 12 losses expected of
the old order are not promised on a spare one. If the spare one loses some with the old order and
none with the new, the cause is shown for that card, and likely for the user's. If it loses none
either way, nothing is shown about either card. A pass on the spare one never stands for the
user's: DMA writes stay off in the kits until the new order has also run clean on the card. There,
at the rate seen, 7,936 writes with no loss would happen by luck about once in 100,000 runs.

## Before it

On a spare card:
1. The decision is the card is spare. The PC has looked at what is on it, and
it is empty.
2. His own card is out of the X51v, and the OS and the test's program are on the spare one.
3. His yes to this run, and the battery under 40 C, in the dock.

On the card, the new order alone:
1. The card searched in the PC's reader (R1345).
2. Kit 22.1's packs back on it and the last test's three files gone, checked by hash.
3. His yes to this run. It writes about 0.5 GB, all inside one 12 MB file of its own.
4. The battery under 40 C, in the dock.

## What it does

| Step | What | Time |
|---|---|---|
| 1 | Makes its own 12 MB file by the processor, not DMA, and finds where it lies | |
| 2 | Fills the last 4 MB of it with a pattern, by the processor: a write that strays there shows | 3 s |
| 3 | Four passes over the first 8 MB, 128 commands of 64 KiB each: old order, new, new, old (the next round the other way round). After each pass every byte is read back from the card and compared | 20 s |
| 4 | Reads the untouched 4 MB again, removes its file | 1 s |
| | Steps 1 to 4 again, 31 rounds in all: 62 passes each way | about 12 min |
| 5 | Goes back to the loader | |

The numbers are not guesses: at 2 in 1,376 the old order should lose about 12 of its 7,936.
Were nothing changed, the chance of seeing none in as many is about 1 in 100,000.

It stops by itself if the battery reads 45 C before a round (with no trusted reading it goes on), if the new order leaves one byte wrong, or if a
write would fall outside its file. A pass of the old order that loses data is counted and written again.

## What the log will say, and what each answer means

| Old order | New order | It means | Then |
|---|---|---|---|
| Refusals or lost pieces | None at all | The order was the cause and the mend holds | The ordinary files' round next, then the user is asked about DMA writes in a kit and a new loader |
| Refusals or lost pieces | Refusals too, every byte right | Not the order alone; the checks catch it and the second try mends it | DMA stays off; the log says which signal, and the cause is looked for there |
| Any | One byte wrong | The mend fails | DMA stays off, the processor writes, as now |
| Wrong bytes and no refusal counted | None | The order was the cause, and the card does not tell of it: the checks alone would not have saved the data | As the first row, and no other write path may rely on the checks |
| Nothing lost | Nothing lost | **It proves nothing.** What run 2 met did not come back | DMA stays off; no claim |

## Can anything go wrong?

- **The old order is the one that lost data**, and where the lost pieces went is not known. That is
  why it has a card of its own.
- **It could hang.** Its round has a time limit and a hang of ours ends in a reset at the loader.
- Nothing in it changes a clock or a voltage, writes the built-in flash, or sleeps.
