# The XScale core: timings measured on the X51v

Facts about the PXA270's XScale core measured on the device, each with the
run that shows it. Intel's manuals are claims until a row here confirms
them ([Intel] in the code). The clocks and voltages are in
[clocks.md](clocks.md); the research behind each line is in
[../research/cpu-full-potential.md](../research/cpu-full-potential.md).

## Multiply: the cost follows the multiplier's size

Measured 2026-10-22 on the X51v at 624 MHz (`rp-probe`'s `mul_chain_*`
rows, `rp_hal_pxa27x::cpu::mul_chain`: 1,000 dependent `mul` + `mov`
pairs a run, `k` in `Rs`), eight runs across four builds, every run within
0.5% of the others:

| Multiplier (`Rs`) | Example | ns per 1,000 | Extra cycles a multiply |
|---|---|---|---|
| fits in 15 bits (bits 31-15 all 0) | 1, `0x4F1B` | 8,192 | 0 (the base) |
| 16 to 27 bits (bits 31-27 all 0) | `0x9E37`, `0x04F1BBCD` | 9,768-9,807 | +1 |
| 28 to 32 bits | `0x9E3779B1` | 11,384-11,422 | +2 |

So the core ends a multiply early by the size of `Rs`, at the 15-bit and
27-bit marks the Core Developer's Manual gives ([Intel] claim confirmed;
16 bits already counts as large). A use of the product right after the
`mul` waits those cycles out. LLVM has no XScale timing model, so it
doesn't keep the product's use away from the multiply: whether other work
fills the wait is luck of register allocation (frame pointers on or off
moved it: ADR-0001 "Measured again"). Code that multiplies in a hot loop
chooses a multiplier under 2^27 (better, under 2^15) where it can: rp-lz4's
hash uses `0x04F1BBCD`.

Signed values with all high bits set count as small too, per Intel; not
measured.

## Clearing memory: the cache's state decides the cost

Measured 2026-10-22 on the X51v (`rp-probe`'s `lz4c_*`, `lz4r_*`, `lz4w_*`
counts; 16 clears of LZ4's 8 KiB table each):

- A clear of lines **not in the D-cache** misses on every store (9,728
  misses, 11,558-14,930 write-buffer stall cycles; ~4,600 cycles a clear):
  stores don't allocate lines, so the lines stay out of the cache and the
  next clear misses again.
- After the lines are **read** (read-allocate), the same clear has **0
  misses and 0 stall cycles**, and they stay in: LZ4's compress on a warm
  table ran 1.4% faster (1,526,413 against 1,547,575 cycles).
- Whether a stack array starts out cached is luck of where it sits.

**Line allocate (CP15 c7, c2, 5) to zero memory hung the X51v** (the
hardware watchdog, Dell's restore prompt): a probe build zeroing an 8 KiB
buffer by allocating each line then storing to it, after a clean and
invalidate of the range and with the lines already cached, never came back
(`local/cardlog/probe-0065.txt` ends in the benchmarks). Not isolated (one
row a run, the owner present, would). The whole-cache clean's own use of
it (a reserved region, then invalidated) is unaffected and in use. Until
isolated: line allocate stays out of data paths.

## Write-allocate on 4 KiB pages: the extended small page

A coarse second-level descriptor of type `0b11` is, on the XScale, an
*extended small page*: 4 KiB, base in bits 31:12, one AP field in bits
5:4, TEX in bits 9:6 with the X bit as bit 6 (Intel's XScale Core
Developer's Manual, "Second-level descriptor"; QEMU's ARMv5 walk takes the
same layout for XScale cores). X with C and B set is write-allocate, as on
a section (bit 12 there). RetroPane writes it for write-allocate pages
only (`rp-kernel-mm::arm::l2_small`, os-build.md O4c-6c), every other
policy staying a plain small page. **Claim, not yet seen on the X51v:**
the emulator models the mapping, not the cache; the device's first Game
Mode run under the OS with Half-Life's region partly paged shows it
(the probe's check 10 reads the words back through it).

## The mini data cache (the CPU gate's V1 and C5, 2026-10-24)

A section with the X bit (bit 12) and C 1, B 0 is cached in the mini data
cache, not the main one (Intel's XScale manual; now shown on the X51v:
`rp-probe` `RP_PROBE_MINI`, `local/rp-probe-mini.txt`, card `probe-0071`).
**It holds 2 KiB:** line walks through a mini-cached window hit up to 2
KiB (~24 ns a line) and miss every line from 3 KiB (~370 ns a line); the
same walks through an ordinary window hit throughout. **Streaming through
it keeps the main cache's hot data:** a 24 KiB hot set re-walked after 1
MiB streamed takes 180 us when the stream went through the main cache
(evicted: ~235 ns a line) and 19 us when it went through the mini cache
(kept: ~25 ns a line). Use: buffers read once (uploads, audio rings,
decoders' input) mapped mini-cached (`mmu::mini_section`, test windows
only so far).

## Page sizes and page-table placement (the CPU gate's C4 and V7)

**`rp-probe` pages run 1 (X51v, 2026-10-22, `local/rp-probe-pages1.txt`,
card log `probe-0068`; `RP_PROBE_PAGES`):** the probe's random hop (4,096
hops, each to a new cache line, chained far apart) over 8 MiB of SDRAM
mapped a second time by `diag::with_window`, each mapping checked to be
the backing's own frames:

| Mapping | ns a hop | D-TLB misses in 4,096 hops |
|---|---|---|
| 1 MiB sections | 448.6 | 0 |
| 64 KiB pages, tables in SDRAM / SRAM | 450.8 / 450.2 | 0 / 0 |
| 4 KiB pages, both tables in SDRAM | 484.1 | 257 |
| 4 KiB, the second level in the SRAM | 475.2 | 257 |
| 4 KiB, the first level in the SRAM | 469.4 | 257 |
| 4 KiB, both levels in the SRAM | 450.2 | 257 |
| sections, the first level in the SRAM | 448.6 | 0 |

So a D-TLB miss on 4 KiB pages costs ~565 ns with both tables in SDRAM
(the slowdown over sections divided by the misses), ~424 with the second
level in the SRAM, ~331 with the first, and **~25 with both in the SRAM**
(the walk's two reads, each a missed SDRAM line otherwise). One run, one
unit. **The chase is the cache's worst case, not the TLB's:** it cycles
through a few pages at a time (257 misses, none at 64 KiB). Run 2 adds a
page-hopping chase (`suite::far_chase`: every hop to the next 4 KiB page)
for the TLB's worst case and what 64 KiB pages save.

**Run 2 (2026-10-22, `local/rp-probe-pages2.txt`, `probe-0069`): the
TLB's worst case.** `suite::far_chase` hops 4,128 bytes each time, so
every hop lands on a new 4 KiB page:

| Mapping | ns a hop | D-TLB misses in 4,096 hops |
|---|---|---|
| 1 MiB sections (tables in SDRAM / the first level in the SRAM) | 448.8 / 448.8 | 0 / 0 |
| 64 KiB pages, tables in SDRAM | 483.4 | 266 |
| 64 KiB pages, the second level in the SRAM | 476.5 | 266 |
| 4 KiB pages, both tables in SDRAM | 1,015.6 | 4,224 |
| 4 KiB, the second level in the SRAM | 880.3 | 4,224 |
| 4 KiB, the first level in the SRAM | 787.7 | 4,224 |
| 4 KiB, both levels in the SRAM | 473.1 | 4,224 |

**Every hop a miss, the cost of a miss matches run 1:** ~550 ns with
both tables in SDRAM, ~418 with the second level in the SRAM, ~329 with
the first, **~24 with both** (run 1: 565 / 424 / 331 / 25); a 64 KiB
page's miss costs the same as a 4 KiB one's (~533 ns, tables in SDRAM)
but comes 16 times less often. So with both levels in the SRAM even the
worst case for 4 KiB pages is 5% over sections (473 against 449 ns),
where with the tables in SDRAM it is 2.26x. Run 1's own chase (a few
pages at a time) repeated its numbers within 0.1%.

**Run 3 (2026-10-22, `local/rp-probe-pages3.txt`, `probe-0070`): TLB
lock-down works.** `cpu::lock_dtlb` (`mcr p15, 0, va, c10, c8, 0`,
recalled from Intel's XScale manual and verified here; Dell's kernel never
locks) and `unlock_dtlb` (`c10, c8, 1`). `suite::tlb_lock`: a chain
through one line of each of 64 pages in turn (twice the D-TLB's 32
entries, every line in the cache, so each hop's cost is the TLB's), 4 KiB
pages, then the first 16 pages locked:

| Page tables | Nothing locked | 16 of 64 locked |
|---|---|---|
| In SDRAM | 568.5 ns a hop, 4,224 misses a pass | 440.9 ns, 3,264 misses |
| Both levels in the SRAM | 117.1 ns, 4,224 misses | 95.1 ns, 3,264 misses |

The locked pages stopped missing (960 fewer misses a pass: 15 of every 64
hops). A walk costs ~544 ns with the tables in SDRAM and ~94 ns with both
levels in the SRAM when the data itself is in the cache (the walk is then
the whole wait; run 2's ~24 ns was the walk's extra over a hop that also
missed the cache). Each locked entry leaves one fewer of the 32 for
everything else: locking pays for pages that are hot but would be evicted
(the vectors, the kernel's stacks, KData), a choice for the memory ADR.


## The performance monitor's interrupt and I-cache locking (2026-11-18, R324)

**Verified on the X51v (Half-Life runs 89-95, port-runner):**

- **An event counter's overflow interrupts at the interrupt controller's
  source 12** (Linux's `IRQ_PMU`). `INTEN` is CP14 c4, c1 (bit 1: `PMN0`);
  the overflow flags are c5, c1 (written 1 to clear); `PMN0`-`PMN3` are c0-c3,
  c2 (`PMN3` at c3, c2, as Intel's manual has it). `rt::start_event_sampling`
  preloads `PMN0` with `-every`, takes a sample on each overflow and preloads
  it again. Run 89: 40,903 samples, one every 200,000 stall cycles (event 0x02).
- **Fetch-and-lock of I-cache lines** (`mcr p15, 0, va, c9, c1, 0`; unlock
  all `c9, c1, 1`; `cpu::lock_icache_line` and `cpu::unlock_icache`).
  Runs 93-95: 512 and 741 lines locked (16 and 23 KiB, at most 24 a set).
  The locked code's I-cache stalls fell (run 93: the heavy half's stall
  cycles 7.2 to 6.0 billion), and every run drew the same last picture.

**What the events say about Half-Life (run 90, the cascade's heavy half at
624 MHz):** of 16.0 billion cycles, the I-cache could not deliver for 44.5%,
loads in flight stalled 19.1% (event 0x02), and the write and fill buffers
were full 3.7% (event 0x08). There were 6 data-cache misses per thousand
cycles. The calm half: 22%, 33% and 8%. Event 0x01 counts cycles, not
misses, so a stall that overlaps another counts in both.

**Not modellable in the emulator:** its event counters read 0, so no event
sample is ever taken there. Its I-cache has no lock: the lock instructions
are accepted and do nothing.

## Coprocessors asked directly (2026-11-18, `rp-probe` `RP_PROBE_HW`, card log probe-0075)

With every access bit of `CPAR` set (it reads `0x3FFF` as Windows Mobile
leaves it), each of CP0-CP13 read once (`MRC pN, 0, r0, c0, c0, 0`, a trap
meaning absent: the undefined entry resumes at a registered fixup, rt.rs):
**CP1** answers (iWMMXt's `wCID` `0x69051020`), **CP6** (the PXA27x's
interrupt controller) and **CP7** answer, both `0` at c0; CP7 is not in our
documents (open). **No FPU:** the VFP's FPSID (`MRC p10, 7, r0, c0, c0, 0`)
traps with CP10 access granted: the X51v's CPU has no floating-point unit,
shown on the device.

**CP7, mapped (2026-11-18, probe-0078):** read at every CRn x CRm
(`MRC p7, 0, r0, cN, cM, 0`, 256 reads): **every pair answers and reads 0**
(no trap anywhere); one earlier run read `0x15` at every cN, c0
(probe-0077), so its value changes with the system's state. Windows
Mobile's only use (found by scanning `nk.exe`'s instruction words; Ghidra
had not made the code a function): its interrupt entry at `0x8C246678`
(reached through the pointer at `0x8C20D770`, right after the idle routine
that writes PWRMODE 1) opens CP0-CP9 (`CPAR 0x3FF`), reads `c4, c1`, tests
**bit 5**, then goes on into the kernel's interrupt path. A status
register read on every interrupt, with no state to configure and nothing
to compute with: not a hidden processor. Likely a bus or interrupt status
word (Intel's other XScale chips reach their bus controller's error
registers through a coprocessor); its exact meaning open.

**The PXA270's buses scanned (probe-0078, pass C):** the first word of every
4 KiB page from `0x40000000`, read through `try_read`, runs of pages whose
first word is non-zero: `0x40000000`-`0x400FFFFF`, `0x40300000`-`0x40400FFF`,
`0x40600000`-`0x406FFFFF`, `0x40900000`-`0x40AFFFFF`, `0x40C00000`-
`0x40CFFFFF`, `0x40E00000`-`0x40EFFFFF`, `0x41000000`-`0x410FFFFF`,
`0x41300000`-`0x413FFFFF`, `0x41500000`-`0x416FFFFF`, `0x43000000`-
`0x43FFFFFF`, `0x48000000`-`0x4C000FFF`; past `0x4C000FFF` (the USB host's
page) a read raised an imprecise data abort the fault catch could not
resume (the image stopped and the loader took over by itself). **The whole space, a MiB at a time (probe-0079 to 0082):** every MiB our
page table leaves unmapped mapped as a device section for the scan, each
MiB's 256 pages counted by what their first word does. Against Intel's map:
`0x40000000`-`0x41600000` answer at the documented units (DMA, I2C, I2S,
UDC, RTC, OS timers, PWM, GPIO, SSP, clocks, keypad, USIM; the others read
0); **`0x41A00000`-`0x43FFFFFF` is open bus**, not a unit: `0x41A00004`
returns exactly the OS timer value read just before it (each page echoes
the bus's last value, which is why the first words seemed to count); **one
real register there: `0x43000000` reads a steady `0x8A12E004`** (open);
`0x44000000`-`0x47FFFFFF` read 0 (the LCD controller, unused here);
`0x48000000`-`0x4BFFFFFF` repeat the memory controller (`0x0ACB2BCC`);
`0x4C000000` the USB host (its first page only: past it a read raised a
late abort); `0x4C100000`-`0x4FFFFFFF` read 0; `0x50000000`-`0x53FFFFFF`
repeat `0x3FF` (the camera interface's reset value). **`0x54000000`,
`0x55000000` and `0x58000000` each raise a late (imprecise) bus abort on
their first word**, the internal memory's clock on or off, so those MiBs
were not read; `0x5C000000` is the SRAM (in use, kit 93). No unit outside
Intel's map answers anywhere a word read reaches; what remains unread is
`0x54000000`-`0x5BFFFFFF`, which faults instead of answering.
