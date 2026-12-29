# X51v built-in flash (M-Systems DiskOnChip G3)

> **Source:** (D) Windows Mobile's flash driver `TrueFFS.dll` (A08 ROM, the
> the device) read from its code, 2026-12-25; facts only, nothing of it is
> here. (L) Linux's `docg3` driver names the same registers (a cross-check,
> facts only). **Nothing here has run on the X51v from our code.**

**The rule: read only.** No write, erase or protection command is sent to this
chip by any image until the decision is so: Dell's bootloader lives in it, and
a device without its bootloader can't be brought back by a card.

## The part

| Fact | Value | Confidence | Evidence |
|---|---|---|---|
| Where | chip select 0, physical `0x00000000` | confirmed | [memory-map.md](memory-map.md) |
| Chip ID (`0x1000`) | `0x0200`, with `0xFDFF` (its complement) at `0x1074`; the driver also takes `0x0100` and `0x0400` | likely | D, L |
| Chips | up to four, chosen by a device-select register; the 256 MB X51v most likely has four of 64 MiB | to confirm | D |
| Page | 512 bytes and 16 spare | likely | D, L |
| Block | 64 pages; 2,048 blocks a chip in two planes, used in pairs | likely | D |
| Error correction | up to 4 wrong bits in each 520 bytes (BCH, 7 bytes); one more code over 7 spare bytes | likely | D, L |

## Registers (byte offsets in the chip's window)

| Offset | Job |
|---|---|
| `0x0800` | data |
| `0x1000`, `0x1074` | chip ID and its complement |
| `0x100A` | which chip answers |
| `0x100C`, confirmed by the complement at `0x1072` | the chip's mode: 5 normal, 4 reset, 6 deep power-down |
| `0x100E` | bus set-up; bit 7 = 16-bit |
| `0x101A` | which register the next read is for (written before each register read) |
| `0x101E` | end of a data transfer |
| `0x1032`, `0x1034`, `0x1036` | the flash's sequence, command and address |
| `0x1038` | control: `0x10` = enabled; bit 0 = ready, bits 1-2 = errors |
| `0x103E` | a no-operation, for time |
| `0x1040`, `0x1042` | error correction: set-up; result (bit 7 = an error seen) |
| `0x1048`-`0x104E` | the error's syndrome, 7 bytes |
| `0x1056`, `0x105C`-`0x1066`, `0x106C`, `0x106E` | protection (below) |
| `0x1070` | how the chip's own start went (`0x4A` = it failed) |
| `0x1078`, `0x107A` | DMA |
| `0x107C` | power mode; bit 7 = ready |

## Reading a page, as Dell does

Choose the chip and enable it; reset the sequencer (sequence 0, command
`0xFF`) and wait for ready. Set the reading mode: fast (sequence 9, commands
`0xA2`, `0x22`) or reliable (sequence 5, command `0xA2`). Start the read
(sequence `0x12`): for each plane, command `0x60` and three address bytes (the
page, plus the block times 64); then command `0x30`, and wait for ready. Turn
to the data (command 5, one address byte, command `0xE0`): the byte is the
place in fours, 0 for the even block's 528 bytes and `0x84` for the odd one's.
Turn error correction on (`0x1040` = `0x9A0F`: bit 15 on, bit 11 the page's
code, bit 12 the spare bytes', then the length), five no-operations, then read
512 + 16 bytes. The result register then says
whether anything had to be corrected.

**The page's code (D, high; L agrees):** BCH over GF(2^14) with x^14 + x^10 +
x^6 + x + 1, four wrong bits in the 512 bytes and the first 8 spare. The chip
gives the remainder in `0x1048`-`0x104E`. The first bit of a byte is its lowest,
and the first bit read is the highest power, so a wrong bit at power `p` is bit
`4215 - p` counted from the page's start.

**Waking it (D, high):** four no-operations, then mode 5 with its complement
`0xFA`, the chip chosen and enabled, and its ID read until it is right twice
running; the same for each further chip. Deep power-down is mode 6 with `0xF9`,
after bits 4 and 5 of `0x1038` are cleared and `0x107C` says ready.

## Ours (2026-12-25, host tests only): `drivers/docg3`

Reading only, and by its make: the commands it can send are a list of eight,
none of which writes, erases or sends a key, and its test chip stops at any
other write. A page goes straight to where it is wanted; the wrong bits are
found without a table (Dell's driver carries kilobytes of them). No table of
the chip in RAM.

## Who uses it

Two copies of the driver run: one over the ROM's own files (write-protected in
software, loaded first), one over the user's files (FAT, a write-back cache).
Both put the chips into deep power-down when idle, except on boards whose
revision (CPLD `0x06` bit 4) says not to.

## How the chip is laid out (2026-12-25, D; likely)

- **Bad blocks from the factory:** a bitmap, one bit a block, **1 = good**, in
  each chip's block 0 from page 4 on (each 512-byte page covers 4,096
  blocks). Linux's `docg3` puts it on the same page.
- **Blocks that wear out later:** the driver keeps its own list, marked
  `UMDBBT` in the spare bytes: 16-bit block numbers, ending with a 0.
- **The partition table** begins with the text `CNAND`. The search looks
  through the first good blocks of each chip, two copies in each. After a
  60-byte head come up to **six entries of 56 bytes**: size, first and last
  block, flags, spare blocks. Each chip holds its own part of the numbers;
  the driver adds them up over the chips.
- **Units are counted, not blocks:** a unit is a pair of blocks (64 KiB, 1,024
  a chip), its 128 sectors from the two in turn. An entry's flags choose the
  reading mode: `0x200000` with `0x400000` reliable, `0x200000` alone fast,
  neither the chip's own. (An earlier reading here gave that job to
  `0x100000`, which is the mending below.)
- **Two kinds of partition:**
  - *Plain* (flag `0x2000000`): the data in order, block after block. Every
    block's spare bytes begin with the mark `S4BB`, so a reader only skips
    blocks that lack it: the kind a small bootloader can read, and most
    likely how Dell's finds the operating system (**to confirm** from a copy
    of the flash: the bootloader itself isn't in the ROM file).
  - *Disk*: sectors through a translation table kept in RAM (2 bytes a
    block, one state byte a block, a few open blocks in detail). It saves the
    table to the flash on a clean stop, so the next start needn't read every
    block's spare bytes; without a clean stop it does. Its erase counter and
    a background clean-up keep the wear even.

## The translation layer: which page holds what (2026-12-26, D; likely)

**The table's words** (each 32 bits, added up over the chips, or or-ed for the
places). Head: byte `0x0C` plain partitions, `0x10` disks (they come after the
plain ones), `0x24` good units set aside at each chip's start, `0x2C` the
version. Entry: word 0 usable units, 1 units' worth of sectors, 5 and 6 the first
and last unit of its data, 7 the first it may use, 8 flags, 10 how many of its
units are half-filled, 11 how far a half-filled unit's 128 sectors are shifted
down (1 = 64).

**Where it is:** the first good unit from the 6th to the 16th of each chip, at its
sector 0 or 4, in the chip's own mode. The `UMDBBT` lists are in the same unit,
at every 4th sector from the 8th, and count units, not blocks.

**A unit with one bad block isn't lost** where the entry's flag `0x100000` is
set: its good block waits, and the next such unit whose good block is in the
other plane becomes a whole one of the two. Starting anew at each partition and
each chip; the last waiting one moves into a taken one's place. A reader has to
do the same steps, or it reads other blocks.

**A disk's units say what they are.** In the first 8 spare bytes, 16 bits each:

| Page | 1st | 2nd | 3rd | 4th |
|---|---|---|---|---|
| a unit's first | the sector (bits 0-10), bit 15 on | which unit's worth of sectors | the unit it carries on from, `0xFFFF` = none | bits 0-3 its turn, one more than that unit's |
| any other | the sector | how many sectors before it were written with it, on the pages before | | |

A sector written again goes on the next free page; a full unit is carried on by
a new one, up to about 7, then all is copied to one. So **the newest copy is the
first met going back from the newest unit's last written page.** A half-filled unit
uses every other page; its last spare byte is left (nearly) all ones, and one with
more than three zero bits was written in the chip's own mode.

**Two units for the same sectors,** neither carrying on from the other, are a copy
cut short: Dell keeps the newer only if it has older ones behind it.

**A page never written** has bit 5 of `0x1042` off (the name in Linux's driver
agrees). It has no code, so without asking that bit it looks damaged.

**Ours (2026-12-26, host tests only): `drivers/docg3/src/disk.rs`,** reading only, to
get files off Windows Mobile's own storage. 2 bytes of RAM a unit where Dell keeps
5 and a page table for each open one, and no saved table to trust. When the newest
copy can't be read, Dell's driver gives an older one without a word; ours says
which it is. Checked against a flash written by the rules above, 2,000 random
writes with bad, mended and worn units and torn pages: that proves ours follows
these rules, **not** that the rules are the X51v's. The first run shows that.

## Protection (D; likely)

Each chip has two protected areas, each with its first and last block
(`0x1060`/`0x1062` and `0x1064`/`0x1066`), its state (`0x106C`, `0x106E`) and an
8-byte key. State: bit 0 a key is needed and not given, bits 1 and 2 writing
and reading are guarded, bit 3 locked by the chip's lock pin, bit 7 the key was
right. `0x1056`: bit 1 the write-once area is locked, bit 2 the lock pin's level
(0 = locked), bit 3 written 1 locks until the next reset. The driver tries an
all-zero key. **Which blocks Dell protects is only in the chip:** the first run
reads those registers and sends no key.

**No write-enable outside the chip was found:** `TrueFFS.dll` touches no CPLD
or GPIO register, so HTC's older programming-voltage switch (R24) isn't used
for this chip.

## Writing and erasing, as Dell does (2026-12-25, D, likely; read only, never sent by us)

- **Before either:** the chip chosen and enabled, the sequencer reset, then the
  mode, the same fast or reliable set as for reading.
- **A write is one page in each of the two planes, together or one alone.**
  Sequence `0x1D`. For each plane: command `0x80`, the place in the page, three
  address bytes; command `0x11` and a wait for ready between the planes. The
  data goes in through `0x0800` with error correction counting (`0x1040` without
  bit 15): 512 bytes, 7 spare, then the chip's own results put in after them, one
  byte from `0x1046` and seven from `0x1048`-`0x104E`, and one last spare byte. So
  the chip works out the code; the driver only copies it. Command `0x10` starts it.
- **An erase is a block in each plane at once:** sequence `0x27`, command `0x60`
  and three address bytes for each, command `0xD0`.
- **The wait** is for the chip's interrupt, with a time limit, then ready (`0x1038`
  bit 0) up to 400,000 looks.
- **Did it work:** sequence `0x31`, command `0x71`, one byte read with error
  correction off: bit 0 failed, bits 1 and 2 which plane. `0x1038` bits 1-2 are
  asked too: bit 2 a protected block, bit 1 a wrong command (**likely**, by what
  the driver returns for them).
- **Read back and compared** only when the caller asks for it.
- **A block that fails** goes on the `UMDBBT` list; nothing is retried in place.

**Ours, when the decision is yes to writing:** each page read back through the error
correction and compared every time, not only when asked, and a page that needed two
or more bits put right as soon as it was written treats its block as worn: found at
the install, not on a later start. The protected areas' block numbers are read from
the chip and refused in the driver, before a command is made.

## What ours should do instead

Dell's translation layer keeps a table for the whole chip in RAM and must be
stopped cleanly. The system is one read-only image, so ours needs neither:
blocks in order, a list of the bad ones, a checksum for every block, and two
copies so an interrupted update can't leave the device without a system. Only
the settings and the files need wear levelling, and that is a design of its own
before any write (R1124).

## Still to read

- The table Dell saves at a clean stop: not needed, ours reads the units.

## The first run (attended, reading only)

Identify each chip, read the start-up status and the protection registers, then
copy the whole flash to the card with every page's error count. It answers how
many chips there are and gives the translation layer something real to be
checked against on the PC, before any driver of ours relies on it.
