# X51v SD card slot (PXA27x MMC controller)

> Spec v0.1, 2026-10-10. Facts only, per [`../CLEANROOM.md`](../CLEANROOM.md).
> **Sources:** (M) Intel PXA27x Developer's Manual, MMC/SD/SDIO controller chapter;
> (S) SD Association, Physical Layer Simplified Specification; (C) AxDroid board
> code; (R) the user's ROM (`pxa27x_sdhc.dll`, `sdbus.dll`, `sdmemory.dll` in XIP).

## Board (C)

| Item | Value | Confidence |
|---|---|---|
| Controller | PXA27x MMC at `0x41100000`, clock `CKEN` bit 12 | likely |
| Card power | CPLD `0x16` bit 0 (docs/hw/cpld.md) | likely |
| Card detect | GPIO12, **active low (0 = card in)** | confirmed (probe with the card in, 2026-10-12) |
| Write protect | GPIO27, high = locked | likely (reads 0 with the unlocked card) |
| Card types | SD, SDHC (the user's 4 GB card works under WM6.1); SDXC to be verified | confirmed for SDHC |

## What Dell's driver does with the slot, and ours (R740, 2026-12-25)

- Dell's `pxa27x_sdhc.dll` watches GPIO12 for a card coming or going, reads the
  tab on GPIO27, and switches the slot's power (CPLD `0x16` bit 0) off when it
  is empty or the device sleeps | D (code)
- An SDIO card's interrupt comes on GPIO109 | D (code)
- With the power off it also stops the controller's clock and drives the six bus
  pins (GPIO32, 92, 109 to 112) low as outputs, so none feeds an unpowered
  card (`0x0204A998`, `0x0204DA50`, `0x0204D9DC`) | D (code), read 2026-12-27
- **The slot's power is no difference between the two with a card in**
  (2026-12-27): his goes off only with the card gone or asleep, ours never, so
  our pins never feed a card without power. When ours learns to take it off
  (an empty slot, the sleep) the six pins go low first
- 82 saved start logs of the X51v: GPIO12 low in 78 and high in 4; GPIO27 low in
  79 and high in 3 | P
- **Ours:** both lines watched while the OS runs (200 ms for the contacts). With
  the tab locked, or once a card has left, every write is refused in the driver
  before a command goes out: the tab is only a switch in the slot, and the card
  that comes back may be another. Emulator only. The card log waits for the tab (one
  refused write used to end it for the run), Game Mode's swap file isn't made on a
  locked card, and a game's own driver reads the tab as it starts: a tab can't move
  while its card is in, and a card that moves in a game is looked at afterwards.
  The log's wait is shown in the emulator (`emu-today-switches`, 2026-12-26: not one
  byte of the locked card changed); the swap file and the game are built, not run. The
  slot's power goes off once a card is seen to leave and on as one comes; not off at the
  start, when a worn contact may call a working card's slot empty.
- **The slot's edge:** GPIO12's and GPIO13's edges are kept by the interrupt layer
  (`rt::watch_gpio`), a game included. The GPIO block's own latch can't be: once any
  pin of its shared interrupt is claimed, that layer clears and disarms every edge of
  a pin nobody claimed (read in `soc.rs`, 2026-12-25). Not shown on the X51v.
- **The card back in its slot (R1168):** it goes on without a restart only if it is
  the same volume, every file the system writes by its place is still there, and the
  settings and the organiser's records in them are the ones last read or written
  here: a card that was in another device meanwhile may have more. After a game
  that a card moved in, nothing is read or written until that look, since the
  kernel has already started whichever card is there. A setting changed while the
  card is out waits for it. The card's own number (CID) is not asked: an exact
  copy of a card differs in nothing else, and its files are the same files. Built,
  tested on the PC, not run.

- **Another card (R1168, 2026-12-26):** a visitor. The user's files on it are read
  and written; the system's settings, records, log and keys wait for its own card,
  and its caches and swap files are never made there. Every sector number of a
  visitor carries the visit (1 to 3) in its top two bits, so a place remembered from
  any other card is refused, whoever remembered it. A visitor over 512 GB doesn't
  fit that and is not used. Built, tested on the PC, not run.

## Controller registers (M)

| Register | Offset | Fields used |
|---|---|---|
| `STRPCL` | 0x00 | `[0]` stop clock, `[1]` start clock (starts the queued command) |
| `STAT` | 0x04 | `[1]` response timeout, `[8]` clock enabled, `[11]` data done, `[12]` programming done, `[13]` end of command/response |
| `CLKRT` | 0x08 | card clock = 19.5 MHz >> n (n = 0..6) |
| `CMDAT` | 0x10 | `[1:0]` response type (0 none, 1 R1/R6/R7, 2 R2, 3 R3), `[2]` data enable, `[3]` write (data goes to the card), `[5]` busy (R1b), `[6]` 80 init clocks, `[8]` 4-bit SD data bus, `[10]` stop transmission (the CMD12 ending a multi-block **write**; without it the controller never issues it: command timeout, `STAT` = 0x142) |
| `RESTO` / `RDTO` | 0x14 / 0x18 | response / read timeouts |
| `BLKLEN` / `NUMBLK` | 0x1C / 0x20 | block length / count |
| `I_REG` | 0x2C | `[0]` data done, `[1]` programming done, `[5]` RX FIFO request, `[6]` TX FIFO request (the FIFO wants 32 bytes) |
| `CMD` | 0x30 | `[5:0]` command index |
| `ARGH` / `ARGL` | 0x34 / 0x38 | argument high / low 16 bits |
| `RES` | 0x3C | response FIFO: nine 16-bit reads |
| `RXFIFO` | 0x40 | receive data, read byte by byte, 32 bytes per request |
| `TXFIFO` | 0x44 | transmit data, written byte by byte, 32 bytes per request |

**Response decoding:** read `v` = word 0, then for *i* in 0..4 read `w1`, `w2` and
form `resp[i] = v << 24 | w1 << 8 | w2 >> 8`, then `v = w2`. For 48-bit responses
only `resp[0]` (the card status, OCR, RCA or CMD8 echo) is meaningful.

**Command sequence:** write `CMD`, `ARGH`, `ARGL`, (`BLKLEN`/`NUMBLK` for data),
`CMDAT`, then `STRPCL` = start clock; wait for `STAT` end-of-response or timeout.

## Protocol (S)

CMD0 (with 80 init clocks) → CMD8 0x1AA (v2 cards echo it; v1 time out) →
repeat CMD55 + ACMD41 (HCS for v2) until OCR busy bit 31 is set; bit 30 = SDHC →
CMD2 → CMD3 (RCA in response bits 31:16) → CMD7 select → CMD16 512 (SDSC only) →
CMD17 reads a block (block address on SDHC, byte address on SDSC).

**Writes (ADR-0013, confirmed on the X51v 2026-10-11):** CMD24 writes one
block, CMD25 a run, stopped by CMD12 with `CMDAT[10]` set. Controller side:
`CMDAT` data enable + write, then fill `TXFIFO` 32 bytes at a time on each
`I_REG[6]` request; `STAT[11]` data done when the last byte went out,
`STAT[12]` programming done after a single block. **The controller's busy
wait on the stop does not cover the card's programming:** the command after
a CMD25 + CMD12 run got no response (`STAT` 0x142: response timeout,
transmit FIFO empty, clock on). RetroPane polls CMD13 after every write
until the card is ready for data and out of the `prg` state, which the
specification allows for up to 250 ms per block. The emulator's model needs
neither the stop bit nor the poll, so neither could be found there.

Measured on the 4 GB SDHC card (4-bit bus, 19.5 MHz, through the FAT layer,
verified by read-back): 36,870 B in 36 ms, 142,848 B in 85 ms (1.7 MB/s),
read back at 1.7 MB/s. A first write after a stale FSInfo hint took 3.7 s:
the free-cluster scan read the FAT a sector per command (1,490 sectors ×
2.5 ms); the hint is kept current afterwards. The scan now reads the FAT in
runs through the loader's 64 KiB scratch (one sector first, doubling to 128
per command), so the same scan is ~18 commands instead of 1,490; what
remains is the transfer itself (~0.75 MB of FAT, roughly 0.4 s at the
measured rate). The device number is still to be measured (the loader's
reply now counts the write's read commands).

### Reads that fail (measured on the card, 2026-10-12)

The card as a USB drive (ADR-0014) reads far more of it than the loader
ever did, and found one weak block:

| Fact | Value | Confidence | Evidence |
|---|---|---|---|
| Block 10880 (inside the first FAT) takes 0.79 s to read alone; every other block measured takes ~4 ms | 794,241 / 794,457 us in two clean reads | confirmed | `cargo xtask card scan 10880 1` |
| Its data was damaged too: 118 of 128 FAT entries impossible values; the mirror (second FAT) intact. Repaired from the mirror: 0.9 ms reads after | confirmed | `card scrub`/`card repair`/`card peek`, 2026-10-12 |
| A multi-block read (CMD18) that reaches it always ends in a read timeout (`STAT` 0x2941: bit 0) | 14/14, then 36/36 failures of the same 64-block range | confirmed | `cargo xtask drive status` |
| After such a timeout the card is still sending: the CMD12 that stops a timed-out read is unanswered (`STAT` 0x2142) and the card reports ILLEGAL_COMMAND (bit 22) in the next response | status 0x00400900 on good CMD17s | confirmed | `drive status` |
| Once provoked, single reads of the block also time out (0x2141), at full clock, a quarter and the minimum clock; clean single reads succeed at ~0.79 s, which looks like the controller's longest read wait whatever `CLKRT` is | 2/3 clean scans succeed, none after failed CMD18s | likely | `card scan`, `drive status` |
| The PXA27x's longest read timeout (`RDTO` = 0xFFFF) is about 0.8 s on this board | inferred from the two above | guess | to measure: time a read that the controller times out |

What the driver does (rp-drv-sdcard): ILLEGAL_COMMAND and COM_CRC_ERROR in
a response describe the *previous* command and no longer fail the current
one; after any failed transfer it sends CMD12 and polls CMD13 back to the
transfer state; CRC-type failures are retried, timeouts go straight to
reading block by block, a single block that times out is retried at a
quarter and at the minimum clock, and a range where a multi-block read
failed is remembered and read block by block from then on. None of that
rescues this block on this card; it does keep every other read working and
the card responsive.

**Resolved (2026-10-12, the decision was the rewrite):** the block wasn't
just slow, its *data* was damaged. Compared with its mirror in the second
FAT (`cargo xtask card scrub` refused: 436 of 512 bytes differ), 118 of the
128 entries held values no FAT entry can have (e.g. `0x23510080` on a
972,800-cluster card); the second FAT, which the boot sector marks as
mirrored (ExtFlags `0x0000`), held zeros (free clusters). `cargo xtask card
repair 10880` restored it from the mirror: verified by read-back, and its
read time went **795,659 µs → 900 µs** (rewritten into a healthy page).
Scanning the rest of the first FAT: blocks 9,374-15,074 all read in under 6
ms; the last 1,901 (to 16,975) outlasted the loader's run limit and the
device reset (the scan fed the watchdog only at its start; fixed). That
range is still to check. A damaged FAT sector on a card is a sign of wear:
keep a backup, and consider replacing it.

## How Dell's driver knows a write failed (read 2026-12-28)

`pxa27x_sdhc.dll` (A08), the handler its interrupt thread calls when the
data ends (`0x0204b508`), reads `MMC_STAT` once and tests, in this order:

| Bit | What | What Dell reports |
|---|---|---|
| 9 (`0x200`) | the flash error | `0xC000000C`, tested before anything else |
| 0 | no data in time | `0xC0000015` |
| 3 | a block read failed its CRC | `0xC000000D` |
| 2 | a block written was refused for its CRC | `0xC000000D` |
| 12 (`0x1000`) | a write's programming done | not set: goes on waiting for it, for runs and single blocks alike |

Ours looked at bits 0 and 3 only until 2026-12-28, so a refused write was
called written (R1344): our own gap, not one shared with Dell. What raises
bit 9 on the X51v's card, and which bit the two lost commands of that day
raised, if any, is not known: no run has logged them.

### File system

`cargo xtask card check` runs a read-only check of the card's file system
(FAT32 or exFAT) through the loader: cross-links, broken chains, sizes,
lost clusters, FAT copies that differ (as block 10880's did).


SDXC cards (64 GB and up) come as exFAT: `rp-fat` reads and writes those
too (folders included, growing as they fill),
through the allocation bitmap, storing a file
that fits one free run with no FAT chain; the loader's `put` and crash
reports mount whichever the card has (`AnyVolume`). Same crash-safety
order as below, plus exFAT's VolumeDirty flag for the duration.

The card is FAT32 (partition type `0x0C`, 4 KiB clusters on the card).
`kernel/fat` (`rp-fat`) reads it and replaces files by copy-then-swap: new
clusters first, FAT links in every copy, then one sector write switches the
directory entry, then the old clusters are freed. The probe lists the root
directory read-only; the loader takes `RPF1` frames (`cargo xtask put`).

### Run logs on the card (the card log, 2026-10-20)

A test image's run log in SDRAM, and its copy in the internal SRAM, are
cleared by a hardware watchdog reset into Dell's prompt (run Z: the
2700G froze the bus): the runs that most needed their log lost it.

**First design, proven on the X51v (2026-10-20, rp-gpubench run H,
`local/rp-gpubench-runH1.txt`, `runH2.txt`, `local/cardlog/`):** the
image itself (`rp-cardlog`, built into rp-gpubench only) reserved
`rplog/<image>-NNNN.txt`, 256 KiB zero-filled in one run of sectors
(`reserve`, crash-safe like `put`), and wrote each log line into it **in
place**: one sector write a line, no directory or FAT change during the
run, so a reset at any moment leaves the file system whole and every line
written before it on the card (the text ends at the first zero byte). H1
returned and its card log matched the SDRAM log line for line (50 lines,
the closing line, 0 refused; slowest sector write 17.4 ms: keep log lines
out of timed parts). H2 logged 40 numbered lines and fired the PXA's
hardware watchdog (into Dell's restore prompt, Mail, the loader): the
loader had no run log left, and the card had every line up to the last
one before the reset, and no closing line.

**Every run now (the vote B, quality audit C24; proven on the X51v 2026-10-20,
below):** the same file and the same in-place writes, but the loader reserves the file
(it has the file systems) for every image it starts, named by `cargo xtask load`
(`name <image>`, checked: 1-24 of `a-z 0-9 - _`), the next number on either card. It
reserves one on the SD card and, when a CF card is in, one with the same name on the
CF card (`docs/hw/cf.md`), deletes this image's files beyond the newest 32 (8 a run),
and leaves the state in SDRAM (`rp_hal_x51v::cardlog`, at `0xA8511000`). Every program
then gets it with no code of its own: the run log's writer (`devices::log_write`) puts
each line on a card when it ends, through the controller the loader set up
(`rp_hal_x51v::cardwrite`: the drivers' single-block write, CMD24 then CMD13, on the
card the loader identified, its address and bus width from the loader; a host test
holds it to the drivers' register writes; the CPU's own transfers, so the program's
DMA channels stay its own). Each sector is built **from the run log itself** (sector
`k` = bytes `k * 512..` of the run log, then of `0xA8520000` for what a long run logs
past the run log's 64 KiB): the card can't say anything the run log doesn't. About 4.3
KiB of each image.

- **"Programming done" is said once** (R1219, 2026-12-26): `STAT[12]` speaks of
  the last single block and goes with the next command, so whoever waits for
  it a second time waits the driver's whole limit (60 million turns: 420 ms in
  the emulator; on the X51v not measured). A kept app picture's header, one
  sector, met it: written the waiting way, then waited for again by the next
  read, which was the next app's file (`emu-buttons`: 28 of 36 taps lost, "the
  card lost a write"). `rp-drv-sdcard` now asks the controller only while a
  block of its own is out, and the card itself (CMD13) otherwise.
- **A line costs the sector's transfer, not the card's programming**
  (quality audit C59, 2026-10-22: the touch loop slowed from a sample
  every 7 ms to 11 ms with every sample logged, the slowest write 61.5 ms,
  90.3 ms in a later run).
  A program's writes return once the block is on the card (data done).
  A line that ends while the card still programs isn't written then
  (the controller's programming-done bit read, the card asked with CMD13
  only after it: a command could clear the bit): it goes with the next
  write, one sector for everything held, or at the next `rt::check_in`.
  `rt::take_mmc` / `devices::take_cf` (a program driving the card itself)
  and the return to the loader wait for the programming. A sector whose
  programming fails is found then: the card is given up on as for a
  refused write and that sector goes onto the other card. Lines back to
  back still wait for each other. The loader's own writes (its drivers)
  wait as before. After a reset the card has had seconds (Dell's boot or
  the loader's restart) to finish. *Built, emulator-checked; not yet
  measured on the X51v (the touch replay with the recorder on measures
  it).*
- **A program that takes the SD controller** (`rt::take_mmc`: rp-sdtime,
  rp-noise, rp-looks...) has it to itself: the log moves to the CF card
  from its next line, with a line saying so (`[card log: the SD card was
  taken by the program; continuing on the CF card]`). A CF test keeps it
  on SD; a program that takes both (rp-storfast), or an SD test with no
  CF card in, pauses it, with a line saying so; a card that refuses a
  write hands over the same way.
- **The loader closes it** when the program comes back (or, after a hang
  that kept the RAM, at its next start): what a pause held back goes onto
  a card, then `[card log closed: the run returned | crashed | did not
  return (closed at the next start); N sector writes, M refused, slowest
  T us, D bytes dropped]`. The closing line is in the run log the PC
  receives too. A file without it is a run that didn't come back and whose
  RAM didn't survive (a watchdog reset into Dell's prompt).
- **After a reset the loader writes a card only if its file still starts
  with the run's first bytes** (a card swapped meanwhile could hold other
  files there).
- `cargo xtask cardlog [image] [number]` fetches the SD card's part and
  the CF card's (`ls cf:rplog`, `get cf:rplog/...`), joins them byte for
  byte (each part holds its stretch at the same offsets, zeros elsewhere)
  and saves the whole log under `local/cardlog/`.

**On the X51v (2026-10-20, the loader installed, CF card in;
`local/cardlog/light-0001.txt`, `run-0001.txt`):** rp-light's card log
was the run log byte for byte (559 bytes, on the SD card, 17 sector
writes, 0 refused). rp-sdtime, the SD speed test, took the SD controller:
the log moved to the CF card with its line, and the two halves joined
into the run log byte for byte (4,694 bytes, 59 sector writes, 0
refused). The slowest sector write was **48 ms** (rp-light) and **141 ms**
(rp-sdtime, on the CF card or the SD card right after its tests), against
run H's 17.4 ms: a log line can cost tens of milliseconds, so timed parts
of a test log after they finish, never inside. Found on the way: the
image's name, sent as its own command before the image, was lost once
while Windows re-found the port after a run (the log was named `run`); it
now goes in the same transfer as the image, and the loader keeps the
bytes after a frame's end for the next frame (it had dropped the rest of
the USB read: the image never arrived).

`emu-cardlog` checks it on the emulator with both cards in: rp-light (on
SD, the CF file unwritten; numbered after 40 seeded files, the 8 oldest
beyond 32 deleted), rp-sdtime (moved to CF, the halves joined), rp-crash
(closed as crashed) and an image that hangs with interrupts off (the
watchdog reset, closed at the next start): each card log equals the run
log the PC received, word for word, and nothing outside `rplog/` changed
on either card. `emu-gpubench` checks every gpubench run's.

### A write's DMA starts after the card's answer (read 2026-12-28)

Dell's `pxa27x_sdhc.dll` (A08) starts the transmit channel in its
command-done handler (`0x0204C238`, by `0x0204BF08` or `0x0204BDA8`): the
response read and found good first. Linux's `pxamci.c` starts a read's DMA
before the command and, on the PXA27x only, a write's after the response,
naming it a workaround for the chip's erratum 91. Intel's own text of that
erratum was looked for and not found.

Ours let the channel run before the command until 2026-12-28, so the FIFO
filled while the controller was still being set up. Whether that lost the
two commands of that day's run is **likely, not shown** (R1344): it fits
that whole commands went from their first block on, and it does not say why
only 2 of 60. Ours now makes the channel ready before the command (the cache
cleaned, the chain written, while the card has nothing to do) and starts it
on the answer.

The loader wrote by DMA too, from 2026-10-16 to 2026-12-28. That day 800
files (200 MB) copied through its drive onto a new 4 GB card left blocks
151936 to 151967 failing every multi-block read. Read one at a time through
the drive (X51v, before anything was written there again), all 32 answered
without an error, each after 733 to 738 ms, and all 32 were wrong:

- the 32 blocks are one flash-sized piece and one of the drive's write
  commands (16 KiB) at once, so the size alone names neither;
- against the file they belong to, **24.9% of the bits are flipped**, 16,458
  from 0 to 1 and 16,187 from 1 to 0; none of the blocks is found anywhere
  else in what was copied. Data never sent, sent late or sent to the wrong
  place would show about half the bits different. **So the right data reached
  the card, and was stored badly there (likely)**: the look of a flash page
  the card can't correct, handed over without an error;
- why it was stored badly is **not known**: a weak page, or the card's
  supply or clock disturbed while it programmed, which would be ours. The
  write order (erratum 91) would not leave this, so it is no longer the
  first suspect for this spot.

The controller took the blocks as good after 735 ms, so that time is the
card's, not the controller's longest wait. The loader writes by the FIFO
from now on, as the OS does.

### Blocks that go bad after they read back right (X51v, the 4 GB card, 2026-12-28)

Read one block at a time with `card peek`, nothing written:

| Fact | Confidence |
|---|---|
| Three ranges of 128 blocks (182016, 189056, 239744) fail; each holds the first blocks of a game file (`E1M1_spr2`, `E1M3_spr1`, `E1M8_spr2.pvr`) | confirmed (the good blocks between match the files) |
| All three files went on by `put`, with the FIFO, and **each was read back and hashed right at once**. They went bad within about 10 minutes, while more was written; the loader was also started again in that time | confirmed; which of the two did it: not known |
| Bad blocks come in runs of 16 KiB (32 blocks), answer after about 0.7 s, and the blocks between them read normally | likely (every 16th block looked at) |
| **The damage is not noise.** Four blocks at three places that should hold the same bytes came back with the same wrong ones | confirmed |
| Bit by bit, where a place was seen with both a 0 and a 1 wanted: 42 follow the data, 42 are stuck (16 at 0, 26 at 1), none is inverted, 21 fit no fixed rule | 8 samples of 16 bytes |

Half following and half stuck is what is left when a page is read mixed with a second one: two pages
in one row of cells, or a page programmed over another. A worn cell gives other errors each time.
So the card's own later work on the row (the second page, or moving data out of its fast area) is
where it goes wrong (**likely**). Why it goes wrong is not known: the card, its supply, or
what we send while it works. **A read-back straight after a write can't find this:** a write's test
has to read again after much more has been written.

### When a block goes bad (X51v, the 4 GB card, round 1 of the card test, 2026-12-28 23:26 to 00:02)

One file of 384 MB, 96 pieces of 4 MiB, 16 KiB a command, four ways mixed (stop as ours or as
Dell's, FIFO or DMA). Loader `a4cd730f` from RAM. 0 errors said while writing.

| Fact | Confidence |
|---|---|
| **Pieces 0 to 88 bad, 89 to 95 good**, read 5 minutes and again 25 minutes after the last write | confirmed |
| So it is not time, and not our reading: of 24 pieces never read before, 20 were bad, and the good 4 are the last ones written | confirmed |
| A piece goes bad once about seven more (28 MiB) have been written after it | confirmed for this order of writing |
| All four ways alike: DMA, the FIFO and the moment of the stop are not what does it. `STAT` bit 12 was not yet set at the end of the data in all 24,576 commands | confirmed |
| The first bad block is number 1728 of the piece in all 89. Two pieces looked at whole, one block in 32: bad at 1728, 1792, 1920 and 1984, nothing else | confirmed; the other pieces' later spots not looked at |
| Data on the card that matches no file of ours: 0 of 12 pieces bad at 1728. It has damaged places elsewhere (blocks 7396256, 7405296, about 700000) | confirmed; whose data it is: not known |
| A blank area reads a block in 0.8 ms, a written one in 4.2 ms | confirmed |

The card moves data from a fast area to its lasting place once the fast area is full, by itself,
while it is sent something else. The damage comes with that move (**likely**), at the same four pages
of each erase block. Our bytes don't pass the bus again then, so the fault is in the card's own copy,
or in what the card gets from us while it copies: supply, clock, commands (**open**; round 2).

### The same four pages, whoever wrote them (X51v, the 4 GB card, round 2 and the old data, 2026-12-29)

Round 2, loader `ee3c2b34` from RAM: 16 pieces of 4 MiB in a row for each change. The last seven
pieces written are not counted (nothing had pushed them on).

| Fact | Confidence |
|---|---|
| Bad: as round 1 16 of 16; no ACMD23 16 of 16; 64 KiB a command 16 of 16; both 16 of 16; clock at 9.75 MHz 16 of 16; 30 ms of rest after each command 9 of 9 | confirmed |
| Bad 32-block groups lie 2, 4 and 2 groups apart (32 blocks, one block looked at in each): from block 1728 of each piece in round 1, from 7328 in round 2 (two pieces looked at closely in each round) | confirmed |
| **Data on the card that matches no file of ours has the same 2, 4, 2** at 1700256 and at 7396256 and 7405216 | confirmed |
| It is the project's spare 4 GB card of October (its logs loader-0001 to storfast-0002), not a new one. Who wrote the old data, and in what device: not known | confirmed; open |
| Damage shows only after about 28 MiB more is written. The first Windows "bad block" event came minutes after the first 200 MB copy to it, 2026-12-28 | confirmed |

**So the card is at fault, very likely:** the same few pages of every erase block don't hold what the
card moves into them. Four ways of writing and five changes made no difference, and noise from the
supply would not pick the same four pages each time. **Not proven:** that needs the same test on
another card, and the supply was not measured. The 32 GB card's fault is another one (R1344: two
writes never kept, at once, no bad block); its cause is still open.

### The same writing on a new brand-name card (X51v, a 32 GB PNY SDHC, 2026-12-29)

The same X51v, dock, slot and test file as the two damaged cards. The card was empty and clean at
55 places of 512 KiB before the first write.

| What was written | Read back | Confidence |
|---|---|---|
| 384 MB by today's DMA order (after the answer), half in 64 KiB commands, half in 16 | 96 of 96 pieces right | confirmed |
| 384 MB by the DMA order every build used until 2026-12-28 (before the command), 64 KiB: 6,144 commands, none refused | 96 of 96 right, twice | confirmed |
| Heretic's 800 files, 200 MB, copied by the PC through the loader's drive, by today's DMA order, and RetroPane's app files | every byte right | confirmed |

- **The 4 GB card's fault doesn't show here:** 89 of 96 pieces were bad there after the same file.
- At the 32 GB card's rate (2 of 1,376) about 9 of the 6,144 old-order commands would have been lost.
- Writing: 5,714 KiB/s in 64 KiB commands, 5,054 in 16 (today's order); 5,705 by the old order.

**What set the other two off, done on this card the same day** (every byte read back and compared;
write errors 0, commands refused 0 in all of it; confirmed on the X51v):

| What was done | Pieces of 4 MB wrong |
|---|---|
| 64 KiB commands over ground laid by 128 and 192 KiB ones, by the FIFO: **what the 32 GB card lost 3 times of 3** | 0 of 24, and 0 of 24 later |
| The same by DMA, today's order; the same by the old order | 0 of 24 each, and 0 of 24 later |
| The loader started again the moment a write ends, as was done to the 4 GB card, 5 times | 0 of 60, and 0 of 60 once more |
| 16 KiB commands by DMA (the old order, then today's), the FIFO, the stop as Dell's | 0 of 24 each |

- **No way we wrote to the two damaged cards damages this one.** So our writing doesn't break a healthy
  card on this X51v, and the likeliest cause is the two cards themselves. Not proven: nobody has
  written them in another device, and the slot's supply was never measured.
- **Speed by the command's length** (DMA, today's order, KiB/s, the middle of three; 0 wrong):

| | 16 KiB | 64 | 128 | 192 | 1,024 | 2,048 |
|---|---|---|---|---|---|---|
| Write | 5,794 | 6,646 | 6,785 | 7,152 | 7,338 | 7,362 |
| Read | 6,863 | 7,402 | 7,454 | 7,502 | 7,597 | 7,608 |

- Of 18 writes three were slower, one each of 128, 192 and 1,024 KiB (3,419, 2,785 and 6,166 KiB/s,
  the slowest command 79 ms or longer): the card tidying up, by the look of it.
- **The loader can take a minute to answer the PC, or not answer,** soon after it starts (twice, reading
  only; the same spot read right six times after). Not explained; Windows reads both drives over the
  same cable just then.

What it asks of us: a copy checked straight after says nothing on such a card. A check has to write
some 40 MB more before it reads back.

### DMA (M; emulator-verified; reads confirmed on the device 2026-10-15)

Multi-block transfers can move by DMA instead of byte-wide FIFO reads:
`CMDAT[7]` sends the controller's FIFO requests to the DMA controller,
request line 21 (receive FIFO, physical `0x41100040`) and 22 (transmit,
`0x41100044`). The channel (`hal/pxa27x/src/dma.rs`) runs a descriptor chain,
4 KiB per descriptor, 32-byte bursts of byte-wide FIFO accesses (`DCMD`
receive: increment target, flow-control by source; transmit: increment
source, flow-control by target), STOP on the last descriptor; done is
`DCSR` STOPINTR, failure BUSERR. The DMA engine owns the cache maintenance
(clean before, discard after a receive), so no caller can forget it, and
accepts only whole cache lines (32-byte aligned, multiples of 32 bytes): a
line shared with other data could be written back over what the device
wrote. Anything else, and single blocks, go through the FIFO as before.

The controller driver watches the card's error bits while the DMA runs (a
failing card never raises the FIFO requests the DMA waits for) and stops the
channel on any failure, so the existing recovery (CMD12, CMD13, retries,
block-by-block fallback) works unchanged.

Rollout, because nothing unproven may touch the card: the loader
self-tests DMA at start-up (8 blocks read by DMA into a buffer pre-filled
with a pattern, compared with the same blocks read one by one); reads use
DMA only if they match. Writes stay on the FIFO until the user runs
`cargo xtask card dma writes` for a session (a `put` is then verified by
read-back). `cargo xtask card dma` reports the verdict and the transfer
count. On the X51v (2026-10-15): "dma reads on (self-test passed), writes
off, 194 transfers".

## Speed (measured, real X51v)

One block per command took 3.85 ms on the 4 GB SDHC card, far more than the
0.2 ms the transfer itself needs at 19.5 MHz on one data line: the card's
per-command start-up dominates. RetroPane therefore switches every card to
the 4-bit bus (ACMD6, argument 2, then `CMDAT[8]` on data commands) and
reads runs of blocks with one CMD18, stopped by CMD12.

On the 32 GB card (2026-10-12) 64-block reads ran at 0.27 ms per block (~1.9
MB/s) where the data itself needs ~52 us at 19.5 MHz on four lines: about
80% of each block is overhead, not the bus. The clock is right (`CLKRT` 0,
the controller's 19.5 MHz maximum). Prime suspect: the receive FIFO is read
a byte per bus access (the controller's FIFO is byte wide; Linux reads it
the same way). `rp-probe` now measures the parts separately (item 58):
`sd_read_block` (per-command cost), `sd_read_64_blocks` /
`sd_read_256_blocks` through the FIFO, and the same by DMA
(`sd_read_64_blocks_dma`, `sd_read_256_blocks_dma`, checked against
single-block reads by `sd_dma_matches`).

**The drive overlaps the card and USB** (item 58, emulator-verified): reads
use the buffer as two halves; while one goes to the PC, the next chunk is
read into the other by DMA, and the DMA's waiting loop sends the first
half's packets (`read_blocks_while`: useful work instead of spinning; the
card driver's retries and fallbacks run without it, unchanged). After a
bulk read the next chunk is read ahead and served if the PC reads on
(`drive status`: `read ahead N`); any write, medium change or reset drops
it. Only with DMA reads on (otherwise reading ahead would only add
waiting). Expected: the drive at the slower of card and USB instead of
their sum; to measure on the device.

## Off the end of the card (measured, real X51v, 2026-10-21)

`rp-sdtime`'s guard run (quality audit C32; `local/rp-sdtime-guard-run1.txt`),
the 32 GB SDHC card (61,067,264 blocks, the loader's and the driver's count
agreeing):

- **Confirmed:** every read and write past the end refused by the driver
  (`read`, `read_many`, `write`, `write_many`, the block-device interface)
  and by the HAL's card-log writer in under a microsecond, no command sent
  (the read count unchanged); a run crossing the end refused whole.
- **New, not understood:** the last block read once, then the second read
  of it failed, and every read after (the last block again, block 0). The
  run didn't log the errors. A guess to test: the card reads ahead past
  its end and reports `OUT_OF_RANGE` in the next command's status, which
  the driver takes as that read's failure; each failing read here was
  again of the last block. The guard run's version 2 logs each result and
  the card's status (CMD13) through a sequence after a last-block read.
- **Version 2 (`local/rp-sdtime-guard-run2.txt`): confirmed.** Every
  failed read returned status `0x80000900`: `OUT_OF_RANGE` (bit 31) with
  the card in transfer state and ready. A read of the last block
  succeeds; the card raises `OUT_OF_RANGE` doing it and reports it in the
  next command's status, whatever that is (a read of block 5 failed after
  one of the last block; a CMD13 straight after showed `0x80000900` and the
  next read was clean). The driver now collects it with a CMD13 after any
  read ending on the last block (quality audit C46).
- **Version 3 (`local/rp-sdtime-guard-run3.txt`): that CMD13 is too early.**
  Sent straight after the last-block read it doesn't find the flag (the
  next read still fails); a CMD13 a few milliseconds later does, and
  clears it. The card raises OUT_OF_RANGE some time after the read
  (likely its read-ahead running off the end). How long: to measure.
  The guard run version 4 (G7) measures it: 20 last-block reads each
  followed by CMD13 every ~50 us for up to 50 ms, then single CMD13s after
  idle waits of 0.1-10 ms.
- **Version 4 (`local/rp-sdtime-guard-run4.txt`): measured, confirmed.**
  After each of 20 last-block reads (the driver's own CMD13 straight after
  it, clean), the bit showed at G7's second CMD13, **76 us after the read,
  20 of 20**; the CMD13 after it was clean. After idle waits of 0.1, 0.5,
  1, 2, 5 and 10 ms one CMD13 found it every time, the next clean. So it
  is raised by a time (under 76 us; a CMD13 takes ~13 us at full clock),
  and it stays until a command collects it. The driver now sends CMD13
  until it shows, 80 at most (~1 ms).
- **Version 5 (`local/rp-sdtime-guard-run5.txt`): the fix confirmed, 19
  checks, 0 BAD.** Every read after a last-block read succeeded; G7's
  CMD13s found no OUT_OF_RANGE left. Open note: in 5 of the 31 last-block
  reads the driver's wait ended without the bit (`end_unseen`) and no read
  failed after: either the card didn't raise it then, or it came later and
  one of G7's clean-up CMD13s took it. Which reads: not logged.
- **Version 6 (`local/rp-sdtime-guard-run6.txt`, 2026-10-21): every wait
  logged, 19 checks, 0 BAD.** 30 of 31 waits saw OUT_OF_RANGE: at the 2nd
  and 3rd CMD13 for G2's two reads, the 5th for G6's two, the 4th for all
  26 of G7's (each after 60 ms of idle CMD13s). **One ended unseen: the
  last-block read straight after G4's refused writes**; the reads after it
  (G5's block 0, G6's) succeeded, so the card didn't raise the bit for
  that read at all (a raised bit fails the next read, version 2). So the
  card doesn't always raise it, and when it does it shows within 5 CMD13s
  (~65 us), well inside the driver's 80. Version 5's five unseen were the
  same kind (nothing failed after them). Why that read didn't raise it is
  open (the only read that followed refused commands; harmless to the
  driver either way: an unraised bit needs no collecting).

## Emulator

QEMU's `pxa2xx_mmci` model with an `sd-card` on `-drive if=sd`. Its response FIFO
packing matches the layout above; writes through its transmit FIFO reach the
image file (`cargo xtask emu` replaces a file on a FAT32 card image through
the loader and checks the image afterwards). Upstream's model never issued a
stop-transmission command (`CMDAT[10]`) and left the previous command's
end flag set, so a driver written for the real controller saw a false
"done" and a card still waiting for data; the fork's model (rp-v0.8.0)
issues it once the transfer is finished, as the hardware does. The model
needs no CMD13 ready wait, so that finding is device-only.

## Polling slows the DMA (2026-10-22, `rp-probe`, X51v)

The driver's DMA wait read the DMA status and the controller's `STAT`
back to back. Pausing 200 spins between the polls made multi-block reads
by DMA 26-28% faster (256 blocks 22.31 -> 15.95 ms, 64 blocks 6.06 ->
4.49 ms; 50 spins gave half the gain, 1,000 no more). A DMA memory copy
polled the same way gains 0.7% only, so it's the controller's own status
reads during its transfer that hold it up. `pxa-mmc` pauses 200 spins;
the poll limits (passes) are backstops, stretched in time only.

## Card layouts and formatting on the device (2026-10-25)

Read by `card layout` (rp_fat:survey, read-only), 2026-10-25, the X51v:

| Card | Partition | File system, formatter | Clusters | Data area starts | Aligned to |
|---|---|---|---|---|---|
| The main SD (32 GB SDHC) | 0x0C at 8192 | FAT32, "MSWIN4.1", label X51V | 32 KiB | sector 24,576 | 4 MiB |
| Spare SD "DELLAXIMX51" (4 GB SDHC), as found | 0x0C at 8192 | FAT32, "MSDOS5.0" | 4 KiB | sector 24,576 | 4 MiB |
| The 8 GB CF (boot folder `RetroPane/`) | 0x0B at **63** | FAT32, "MSDOS5.0" | 4 KiB | sector **32,831** | **512 B** (odd sector) |
| Old SanDisk SDCFB-1024 (1 GB CF), as found | 0x06 at **63** | FAT16, "MSDOS5.0" | 16 KiB | sector **586** | **1 KiB** |

Sector 63 is the 1990s cylinder-head-sector habit; with it, every cluster
of the two CF cards straddles the card's flash pages. RetroPane's
formatter (ADR-0036) on the same cards: the SanDisk FAT16 at sector 4096,
data at 8192 (4 MiB); the spare SD exFAT data at 16,384 (8 MiB), FAT32 at
24,576 (4 MiB).

**Writes, 768 KB through the loader, the spare 4 GB card, one run each:**
as found (FAT32, 4 KiB clusters) a new file 358-376 ms, a replacement 551
ms (13-25 FAT reads to find space); RetroPane's exFAT (32 KiB) 349-460 and
347 ms; RetroPane's FAT32 (32 KiB, aligned) 345-437 and 344 ms. Formats on
the device: exFAT 304 ms, FAT32 with the six kit files kept (read into
RAM, put back, read back) 1,092 ms. Windows 11 read the exFAT card (label,
the `autorun.inf` icon), wrote a photo to it, and `chkdsk` found no
problems on it; its delete of `haret.exe` was refused on the card (the
file byte-identical after), while Explorer showed it gone (reminder R51:
the ruling A).

## A card out and in again (R740, 2026-12-25)

A card that leaves the slot loses its address and answers no command until it is
started afresh, so nothing can reach it by accident. What can go wrong is after:
the system writes its log, settings, organizer, faces and swap by their place on
the card, and a PC may have moved files meanwhile, or the card may be another.
Ours starts it, compares the volume's serial, start and size, and looks each of
those files up; writes stay refused until all agree. A save half done is dropped
(its space was still marked free). Changes to the card that leave our files alone
are accepted; what is kept in memory of the files (the song list) is as it was
until next read. GPIO12's edge latch catches a card swapped between two looks or
during a game. In the code and tested on the PC; not on the X51v.

## How Dell's driver writes, and what it does with an idle card (read with REA 2026-12-27)

From `sdmemory.dll` (A08, all 89 functions decompiled) and `pxa27x_sdhc.dll`. Facts only.

| Fact | Where |
|---|---|
| **A write is cut into commands of 64 blocks (32 KiB)**, whatever the caller gives: `BlockTransferSize` = 0x40 in the ROM's registry, 8 if missing | `DSK_Init` 0x023F4510, `default.hv` |
| Each piece is copied into a buffer of the driver's own, sent as CMD25 and stopped by CMD12; one block goes as CMD24 | 0x023F5584, 0x023F6034, 0x023F5BF4 |
| **The card is never told how much is coming** (no ACMD23), nor asked whether it is ready (no CMD13 but after a failure). A command is tried 10 times | 0x023F5BF4 |
| Its data goes by DMA. The programming is waited for by the controller's interrupt (`STAT` bit 12), then the bus clock is stopped | `pxa27x_sdhc.dll` 0x0204B508, 0x0204C238 |
| **A card left alone for 2 s is deselected** (CMD7 with address 0, then its state read until it says standby, 3 tries), and selected again before the next request: `IdleTimeout` 2,000 ms by default | 0x023F58B8, 0x023F57F8, 0x023F5ACC |

**What ours does otherwise:** 64 KiB a command by DMA, from the caller's own memory
(no copy), CMD13 until ready. Ours does not deselect an idle card.

**The OS did not do that until this day: its writes went by the CPU** (`set_dma(true, false)` in
`shell/today/src/main.rs`, from when only reads were proven), where Dell's and our own loader's go by
DMA. On the same card the same 64 KiB commands gave 1,905 KiB/s by the CPU and 2,900 by DMA
(docs/research/storage-speed.md, B4). On from then until 2026-12-28, when two write commands of 64 KiB by
DMA were lost without a word (R1344); off again until a run on the X51v has every byte right.
**The CPU's way loses the same two (2026-12-28, `docs/reports/runs/2026-12-28-sdreplay.md`),** so
the switch protects nothing. Both ways send the same commands: 64 KiB or more each, and ACMD23
before every one, which Dell's driver never sends.

**It is not every card (2026-12-28, `docs/reports/runs/2026-12-28-sdcause.md`).** The same 14 rounds on
two cards: a 32 GB one lost the same two commands in every way that sent 64 KiB over ground a longer
command had just laid, and told us it had kept them (ACMD22 128 blocks, CMD13 0x900); a 4 GB one lost
none. Neither the announcement, the DMA, haste nor the place sets it off. 32 KiB a command lost nothing
on either, one round of each kind only: not a cure yet. It costs 23 to 32% of the writing speed on the
32 GB card and 1 to 6% on the 4 GB one.

**Where the rest of the time is.** Of a 64 KiB command by DMA (B4) 20.3 ms are the data, the card holding
the bus busy between blocks, and 1.5 ms the wait after the stop. So the stops are about 7%, less than
first written here, and one long command (R1340) may gain little by itself: the card's own pauses
(up to 108 ms, visit 1) are most of it.

**Why ours swings from 1,034 to 4,765 KB/s (read from both logs of 2026-12-28, 16 writes of 4 MB by DMA).**
The times are of two kinds, with little between: three writes ran at 4,468 to 4,765 KB/s, and thirteen took 1.0 to
3.1 s longer. Each of the three came right after a slow one. The place in the card (its 4 MB block, or half
a block off) doesn't tell them apart. So the driver reaches 2.4 times Dell's 1,911 KB/s, and what is lost is the
card's own pauses, 17 to 471 ms at the longest. Likely, not shown: it clears old data away as it needs room, and a write that
finds room made is a fast one. Two of those writes were lost (R1344), so none of these counts as a win.
- **Dell's 1,911 is one write.** It may be one of the slow kind too: only several on each side can be compared.
- **192 KiB a command gave 3,077 KB/s and 64 KiB 1,900,** one turn each before that run was stopped (R1340): too few
  to tell the length from the card's mood. The turns are swapped and doubled in the test since.
- Erasing a file's place before writing it (CMD32, 33, 38) would tell the card its old data is not wanted. Neither
  driver does. A wrong address there erases someone's file, so it is tried on a spare card only.

**How Dell's bus driver starts a card** (`sdbus.dll`, all 244 functions, 2026-12-27; facts only):
- The card is woken at **100 kHz**, asked every **50 ms** whether it is ready, for 2 s at most
  (`PowerUpPollingTime`, `PowerUpPollingInterval` can change both). Then 25 MHz is asked for, which this
  chip gives as 19.5. Ours wakes it at 304 kHz and asks again at once, 2.5 s at most: a card is found ready
  up to 50 ms sooner, and a slow one is given longer.
- After a sleep the whole start is done again, from the reset command on, and the card's old place is kept.
- SDHC cards are handled (the high-capacity bit is asked for), so 32 GB is no limit of Dell's driver.
- A request that fails is tried again as `RequestRetryCount` says.

**A read's wait rested, not polled (worked out 2026-12-31, not yet run on the X51v).** A 512-byte block takes 1,024
clocks on the four data lines and some 18 more around them: 53.4 us at 19.5 MHz, so 32 KB is there after 3.4 ms at the
soonest and nothing the processor does makes it sooner. Our driver polled the channel all that time: 129 reads of a song
in 10 s, 1.76 MB, are some 220 ms of the 585 the song keeps the processor awake (docs/reports/runs/2026-12-31-sound-cost.md). `DTADR` says how many
bytes are still to come; the thread rests for the least time they can take, looks, and rests again for what the card's
own wait left over; under 100 us it polls as before. Four rests in a row with nothing moved and it polls to its limit,
so a card that has stopped ends as it always did.
