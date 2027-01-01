# The SD fault's cause: the card, or something we send it

R1344. Inside the whole OS, hands off, in the dock. Built with `RP_DRIVERTEST_ORDER=over`, which
until 2026-12-28 was the replay (`sd-replay-card.md`). **Run on two cards on 2026-12-28:
`docs/reports/runs/2026-12-28-sdcause.md`.** The test built today has other rounds.

## What is known

- Three runs of three on the X51v, the same round lost commands 49 and 52 of its 64 KiB pass over
  an area a 192 KiB pass had just written: twice by DMA, once by the FIFO
  (`local/rp-sdreplay-20261228.txt`). The card held the pass before's words there. No error was
  told, and our driver sent every command it should have (406 of 406).
- Dell's driver sends at most 32 KiB a command and never announces a run (ACMD23). Ours sends
  64 KiB or more and announces every one, by either way (docs/hw/sd.md). That is the first
  suspect, not a finding.

## The fourteen rounds

The round that loses, its two passes, by the FIFO, in a new file of the test's own each time. One
thing is changed in each. The OS's own way comes first, fifth and last (14).

| Round | Way | If it loses nothing while "the OS's own" does |
|---|---|---|
| 1, 5, 14 | The OS's own | (all three must lose, or a clean round says little: the log's last line says which) |
| 2 | One command left out on purpose | (it must be seen: the test's own check) |
| 3, 8 | No announcement (ACMD23) | The announcement does it: leave it out, as Dell does |
| 4 | Dell's: 32 KiB a command, no announcement | As 3; if 3 loses and 4 doesn't, the length does it |
| 6 | The card asked after each command what it kept (ACMD22) and its status (CMD13) | The questions' time or the asking hides it; if it loses, whether the card knew |
| 7 | 100 ms of rest after each command | We are too quick for the card |
| 9 | Each command read back at once, sent again if wrong | (whether a guard would see it and mend it, and what it costs) |
| 10 | 64 KiB commands only | The change of length does it |
| 11 | 128 KiB commands before, not 192 | (whether the lost pair moves with the length) |
| 12 | The same 1 MB further on | The place does it; the same pair lost there: the sequence |
| 13 | 32 KiB a command, each announced | With 3 and 4: the length, not the announcement |

If every way loses, Dell's included, it is most likely the card: the same pattern through Dell's
own driver under Windows Mobile then settles it. That has to wait for this answer, as this run
sends what Dell's driver sends and needs no hands.

## After a loss

A lost piece is sent once more, read again, and read a third time after the others: whether a
second write takes. **The rounds then go on**, unlike the last test's: the losses are the thing
measured and lie in the test's own file. A wrong byte in any other step still ends all writing.

## Before it, and what it writes

1. The owner's yes. In the dock.
2. The three `rp-group-*.tmp` files the last run left removed by the loader's own `rm`, and this
   image's test program put in Calculator's place: the card holds the last one's.
3. About 40 MB a round, under 0.6 GB in all, in three files of its own, removed after each round.
4. The card is asked its own number first (it is let go for that and taken again; maker, name, revision and date on the log, not its serial number); if it doesn't
   answer, nothing is written.
5. The loader can't show the battery's warmth: the test reads it, does not begin at 40 C and ends
   at 45, where the OS has a trusted reading.

About 7 minutes by calculation: the last run's one round took 31 s. Nothing in it changes a clock
or a voltage, writes the built-in flash or sleeps. It could hang; then the watchdog resets it.

## Its emulator pass, 2026-12-28

Passed at 16:10, first try, rp-v0.55.0. Image SHA-256
`35916edc1d9be191057495f14b697e79824555ccfeeddf63c7ad0383689cb5b6`, the test's program
`b56d31c89bf0260325bb...`. 14 rounds, 28 passes: 0 bytes wrong in 27, and in the 28th the one
command left out on purpose, seen, and right after one more try. 4,178 commands and 279,552 KiB
straight to the card, the file system's own writes beside them. Its last line there: "the OS's own
way lost in 0 of 3: A ROUND THAT LOST NOTHING PROVES LITTLE", as it should where no write is lost.

# The next test: 26 rounds, every remedy at the lengths the OS writes

Built 2026-12-28 with `RP_DRIVERTEST_ORDER=over`. Passed in the emulator that day at 18:40, lint
and PC tests with it. Image SHA-256 `f5e72d816f3668b9addde37380617a603b264d434ad0684f0baf230c155e0a0e`.
**Not run on the X51v; each card's run needs the owner's yes.** The 4 GB card first, then the 32 GB one.

Same, LeftOut, One, Real, Dma, Capped, Aged, Erased, One, Dma, Reselected, Tried, Same, Real,
Capped, One, Erased, Dma, Reselected, Tried, Capped, Real, Erased, Reselected, Tried, Same.

| Way | Rounds | What |
|---|---|---|
| Same | 3 | The old way that loses: 192 KiB commands, then 64 KiB over them |
| LeftOut | 1 | The control: piece 20 left out on purpose |
| Aged | 1 | Same, 4 MB written elsewhere between: minutes at most, so a clean one is a hint only |
| Real | 3 | The OS's own lengths, no ceiling |
| One | 3 | The same, no command over 64 KiB, over ground laid so too |
| Dma | 3 | As One, by DMA |
| Capped | 3 | No command over 32 KiB, over ground of 192 KiB commands |
| Erased, Reselected, Tried | 3 each | No command over 64 KiB, over ground of 192 KiB commands laid anew before each pass, with the place erased, the card let go and taken again, or each write read back and sent again up to ten times |

The OS's lengths, a pass each: 252, 64, 32, 4, 32 KiB (an app's save); 64; 32; eight of 512 bytes
with 16, 11.5, 28.5 and 4 KiB; 61.5 and 2.5; four of 16; 4, 8, 32, 3.5, 0.5 and 16.

No limit at the start; it stops at 48.0 C, and the last page then says STOPPED EARLY. Its log's
last lines give each round's ground, losses and speed, the remedy's time in it. If the old way
loses in fewer than 3 of 3, a clean way proves nothing.

**Not covered:** the run log's own writer and the loader, which don't pass this driver; ground laid
days ago; other cards than the two; a full card.
