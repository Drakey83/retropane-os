# X51v noise sources for the random number generator

> **Sources:** (M) Intel PXA27x Developer's Manual (clocks, OS timer,
> performance monitor); (D) TI TSC2046 datasheet; (P) RetroPane's own
> probe and `rp-noise` runs on the owner's X51v. Design: ADR-0029.

What each noise source holds, measured on the device. Until a source has a
measured row here it earns **no credit** (ADR-0029 R1): the generator
can't make keys from it.

## Facts so far

| Fact | Value | Confidence | Evidence |
|---|---|---|---|
| The 32.768 kHz oscillator is on and stable under Windows Mobile | `OSCC = 0x0000000F`: bit 0 OOK (stable) and bit 1 OON (on) set | likely (bit names as we read the manual; `rp-noise` reads it again) | (P) probe 2026-10-11, `probe-2026-10-11.md` |
| So the 32 kHz clock is its own crystal, independent of the 13 MHz one that makes the core clock and OSCR0 | follows from OON | likely | (M), (P) |
| The 32.768 kHz oscillator is on under RetroPane too, and the core runs at 624 MHz under the loader | `OSCC = 0x0F`; `CCCR 0x02000310`, `CCSR 0x30000310`, `CLKCFG 0xB`; the cycle counter measured 624.001 MHz against the 3.25 MHz timer | confirmed | (P) `rp-noise` run 1, 2026-10-15 |
| **OS timer channel 5 counts the 32.768 kHz clock only with `OMCR5` bit 6 set (`0xC1`)**; `0x81` (as the manual reads), `0x01`, `0x82` (1 ms) and `0x84` (1 us) never counted, whichever register was written first. Channels 6 and 8 with `0x81` don't count. **Channel 11 with `0x81` is inconsistent**: it counted in run 3, not in run 4 | `0xC1`: 65-66 counts in 2 ms (32.8 kHz) in runs 3 and 4 | confirmed for channel 5 (runs 1-4) | (P) runs 3 and 4, 2026-10-15; modelled in the emulator as found, channel 5 and channels 6 and 8; channel 11 left counting (rp-v0.14.0, emulator.md) |
| **Why: `OMCR` bit 6 (P) keeps a channel counting past its match; without it the channel stops at its match** (at once when the match register holds its reset value 0: "never counted") | 2026-12-11 overnight restart loop: `0x81` on channel 5 counted 65 in 2 ms in some runs and 5 in others, by the match value the previous run left; every run that sampled with `0x81` missed its first tick and was refused (the rows alternated), every `0xC1` run was healthy | **confirmed** (2026-12-11 06:15, the probe with a match at 10 after 389 loop runs with none refused: `0x81` on channels 5, 6, 8 and 11 and `0x84` counted 0 -> 10 and stopped, `0xC1` counted on; and the count written before the mode never starts: `0x81` count-first 0 -> 0) | (P) loop of 2026-12-11, `noise-0036`/`noise-0037`, the 06:15 card log |
| A 32 kHz tick's interrupt reaches the core in steps of **24 core cycles** (26 MHz at 624 MHz) | run 4: every interval a multiple of 24 cycles apart (18,984-19,104) | likely | (P) run 4 |
| The cycle counter `CCNT` is CP14 c1, c1 (`PMNC` c0, c1; bit 0 enable, bit 2 reset, bit 3 count every 64th cycle) | | confirmed (run 1 counted at the core clock) | (M); the emulator fork models the same encoding |
| TSC2046 single-ended inputs: `TEMP0` 0, `VBAT` 2, `AUX` 6, `TEMP1` 7 (SER = 1, reference on with PD = 11) | | confirmed (datasheet) | (D); whether Dell wired `VBAT`/`AUX` is unknown |

## Measurements

Runs 1-4 (2026-10-15, under the loader, 624 MHz; interrupts off except
run 4's timer ticks; B and
T agreed between runs within a few percent, except `TEMP0` (0.98, 0.51,
0.46 bit) and `TEMP1` (0.02, 0.86, 0.48): both drift between runs): the
on-device first look (SP 800-90B's most-common-value estimate). NIST's
full tool hasn't been run yet; its estimate can only be lower (it takes
the lowest of ten), so these are ceilings.

| Source | Samples | What it showed | MCV estimate (ceiling) | Verdict so far |
|---|---|---|---|---|
| A two-crystal jitter (run 3: core cycles between 32 kHz ticks, polled) | 1,000,000 in 30.5 s | Almost only two values, 19,176 and 18,672 cycles (mean 19,043 = 624 MHz / 32,768): the **504-cycle step is one poll of the timer register** (~0.8 us), and which value comes is a near-regular beat between the two crystals (a short sample every 3-4). A predictor trained on the first half guesses the second half 94% right from 3 samples back, 98.4% from 48 (and still improving); LZMA packs the low bytes to 0.07 bit a sample | 0.44 bit | **At most ~0.02 bit a sample as sampled**: the crystals' real jitter is far finer than the 504-cycle poll. Not creditable this way; see "What next for A" |
| **A by interrupt, every tick** (run 4: `CCNT` on IRQ entry) | 1,000,000 in 30.5 s, 0 ticks missed | Five values 24 cycles apart (18,984-19,104): the polling step of run 3 (504) is gone. Still mostly the crystals' beat: a predictor trained on the first half guesses the second half 55% right from 1 sample back, 90% from 4, **95.7% from 16, and no better from 24 or 32** (the plateau is the part no history explains). LZMA: 0.30 bit a sample | 1.61 bits | **~0.06 bit a sample (upper estimate)**, ~2,000 bits a second; credited at half (ADR-0029) that would be 256 bits in ~0.25 s, **if NIST's tool and the restart test agree** |
| A by interrupt, one tick in 16 (run 4) | 100,000 in 48.8 s, 0 missed | Six values; 94% predictable from 1 sample back, plateau 94% | 1.10 bits | ~0.09 bit a sample: **no more than per tick**, so the noise comes from each interrupt's crossing into the core clock, not from phase drifting over time. Spacing out doesn't pay; every tick does |
| B one-clock jitter (cycles for 64 SDRAM reads, low byte) | 1,000,000 in 15.6 s | 9 values (9,662-10,553 cycles); 87% are 9,726; 9,738 occurs **31,250 times, 99% of them exactly 32 samples apart**: a fixed pattern, SDRAM refresh most likely; 78% of samples equal the one before | 0.19 bit | Weak and partly periodic: mixed only, as ADR-0029 planned |
| T `TEMP0` (12-bit) | 1,000,000 in 18.5 s | 878-882, 5 values; 67% equal the one before (slowly moving) | 0.98 bit | Some noise, strongly correlated: the full tool will be well below this |
| T `VBAT` | 1,000,000 | 0-4, 93% read 1 | 0.11 bit | **Not wired to the battery** on the X51v (reads near 0) |
| T `AUX` | 1,000,000 | 3,834-4,095, 262 values, 58% read 3,837; rare excursions to full scale | 0.78 bit | Near full scale (tied high or a divider); some noise, correlated |
| T `TEMP1` | 1,000,000 | 1,058-1,059, 98% one value | 0.02 bit | Dead for this purpose |
| Restart test (A) | 2 rows (run 3 polled, run 4 by interrupt) | Needs many runs, from the loader and from power-up | | Next |

After run 4: **A taken by interrupt, every tick, is the first source that
might carry the generator.**

**NIST SP 800-90B `ea_non_iid` on run 4's `noise-ai.bin`** (2026-10-15;
NIST's tool at commit 87c104d, built in WSL): samples as 3-bit symbols,
`(cycles - 18,984) / 24`, 1,000,000 of them. **H_original = 0.0629 bit a
sample** (the lowest estimator, Multi Markov Model with Counting; Lag 0.12,
LZ78Y 0.87, MultiMCW 1.61); H_bitstring 0.028 a bit, so min(0.0629, 3 x
0.028) = **0.0629**. The low byte as 8-bit symbols gives the same 0.0629.
This matches the predictor above (95.7% right).

So A by interrupt: **0.0629 bit a sample x 32,768 a second = ~2,060 bits a
second**; at ADR-0029's half credit, ~1,030, so **256 bits in about 0.25 s**
of boot. Still before it earns credit in the kernel: the restart test
(many runs, including power-ups: is a fresh boot's first second as
unpredictable?), and a second device's or day's run to see the estimate
holds (temperature moves the crystals). Polled A, B and the touch controller stay mixed
only: ADR-0029's rule (credit only after measurement) did its job.

### What next for A (owner's choice, 2026-10-15: options 1 and 2 together)

`rp-noise` version 4 takes every tick as an interrupt and timestamps it as
the IRQ path is entered (`noise-ai.bin`, 1,000,000 samples), then one tick
in 16 (`noise-as.bin`, 100,000 samples, the low 16 bits of each ~305,000
cycles). Run 3's polled file was `noise-a.bin`.

The noise between two crystals is real but tiny per tick (a crystal's
jitter is picoseconds; one core cycle is 1.6 ns); polling a slow timer
register only sees it in 504-cycle steps. Ways to see it finer, each a
test-image change measured the same way:

1. **Timestamp the timer's interrupt** instead of polling: arm a match
   on the 32 kHz channel and read `CCNT` first thing in the handler. The
   step becomes the interrupt path's few cycles, and the path's own
   variation (crossing from the 32 kHz domain into the core's) adds noise.
2. **Space the samples out**: phase noise adds up over time (a random
   walk), so one sample every N ticks holds more unpredictable phase;
   fewer samples per second, more entropy each.
3. **Wake from idle on the tick** and timestamp the wake-up: the core
   restarting its clock is another crossing.

### Ticks the core can't keep up with (R669, 2026-12-09)

ADR-0029's generator (`rp_wifi_x51v::generator` and `rp-wifistart`'s copy)
arms OS timer channel 5's match one 32 kHz tick (30.5 us) ahead each
sample. A match already past never fires, so (1) the first arm is retried
from a fresh count up to 4 times, as `rp-noise`'s sync does, and (2) at
each missed tick the ticks between samples double, up to 16. A sample
across k ticks holds at least one tick's jitter, so each is credited at
the measured rate as before (conservative). On the X51v the spacing stays
1 (2 s for 65,536 samples); in the emulator, whose time is the PC's, it
reaches 16 (about 33 s) and both health tests pass. A failure now prints
the channel's count, its match and `OSSR`/`OIER`. Before this, the
generator had never run in the emulator, and one missed first tick there
lost every run.

## How to measure (`rp-noise`)

The test image reads only, apart from its result files on the card; it
returns to the loader by itself after about two minutes.

1. In the emulator first: `cargo xtask emu-noise` (plumbing only: the
   emulator's timing is the PC's, docs/hw/emulator.md).
2. On the device, **only when the owner says go**: `cargo xtask load
   rp-noise`. The run log gives a first look at every source (range,
   distinct values, the 90B most-common-value estimate).
3. Everything rp-noise writes is in its own folder on the card,
   `rpnoise/` (since 2026-10-20; the card is shared, and a drive benchmark
   once replaced a file it kept in the root). Fetch the files:
   `cargo xtask get rpnoise/noise-ai.bin` (and `noise-as.bin`,
   `noise-b.bin`, `noise-t0.bin`, `noise-vb.bin`, `noise-ax.bin`,
   `noise-t1.bin`, `noise-ri.bin`, `noise.txt`, all in `rpnoise/`).
4. Each run adds one row to `rpnoise/noise-ri.bin` (the restart test, up to
   1,000 rows), only if the run was healthy (no missed tick, varied, no
   zero, within 2,048 cycles: ADR-0029 R6). With `rpnoise/noise-quick.txt`
   on the card (`cargo xtask put <file> rpnoise/noise-quick.txt`) a run
   does only that row, ~10 s a run; `local/noise/restart/loop.sh` repeats
   it to 1,000 rows and copies the file to the PC every 50. Runs from the
   loader, and about 20 from a fresh power-up, give the start-up picture
   ADR-0029 asks for.
5. On the PC, NIST's tool (github.com/usnistgov/SP800-90B_EntropyAssessment,
   built in WSL): the files hold little-endian 16-bit samples; take the
   low byte of A and B (8 bits a symbol) and the 12-bit TSC values as two
   bytes or their low 8 bits, then `ea_non_iid -v <file> 8`, and
   `ea_restart` on `noise-ri.bin` (1,000 bytes a row).
