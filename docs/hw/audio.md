# X51v audio (WM8750 codec, PXA27x I2S and I2C)

> Spec v0.1, 2026-10-12. Facts only, per [`../CLEANROOM.md`](../CLEANROOM.md).
> **Sources:** (M) Intel PXA27x Developer's Manual, I2S and I2C chapters;
> (W) Wolfson WM8750 datasheet (public); (C) AxDroid board code, via
> `docs/research/hardware-inventory.md`.

## Board (C)

| Item | Value | Confidence |
|---|---|---|
| Codec | Wolfson WM8750 (stereo DAC/ADC, headphone and speaker drivers) | confirmed (code) |
| Control | PXA27x standard I2C, GPIO117 (SCL) / GPIO118 (SDA) | confirmed (code) |
| Codec address | 0x1A or 0x1B (the WM8750's CSB pin; not recorded): the driver tries both | unknown |
| Audio data | PXA27x I2S, GPIO28-31 and GPIO113 (system clock) | confirmed (code) |
| Speaker amplifier | **CPLD `0x14` bit 1** (on only for the speaker, Dell waits 70 ms; 5 ms was as quiet, 2026-12-26, `docs/reports/runs/2026-12-26-rp-tone-listen.md`); GPIO82 is the codec's I2C gate, not the amplifier | **confirmed** (device: Windows Mobile measured 2026-10-18, `rp-tone` run 9 played on the speaker) |
| Headphone detect | **GPIO83, high = plugged in, valid only while the codec is powered and set up** (likely the codec's own jack-detect output) | **confirmed** (device, 2026-10-18: under Windows Mobile and `rp-tone` run 9) |
| Microphones | The built-in on the codec's `LINPUT1`, a headset's on `LINPUT2`; Dell records from the headset's when GPIO83 says plugged in **and GPIO96 reads 0** (so GPIO96 low = a microphone on the plug; a plain headphone plug left it at 1 in our runs) | code (Dell `wavedev.dll` A08 `FUN_02464ff8`, `FUN_024656d4`, read 2026-12-17); device run pending (R830) |

## PXA27x side (M)

- I2C (standard unit): registers from `0x40301680` (`IBMR`; `IDBR` +0x08,
  `ICR` +0x10, `ISR` +0x18, `ISAR` +0x20), clock `CKEN` bit 14. A write is
  start + address (`ICR` START | TB), data bytes (TB, STOP on the last), each
  ending with `ISR` ITE; `ISR` ACKNAK set means refused; `ICR` MA sends a
  stop after a refusal.
- I2S: registers from `0x40400000` (`SACR0`, `SACR1` +0x04, `SASR0` +0x0C,
  `SADIV` +0x60, `SADR` +0x80), clock `CKEN` bit 8. The PXA is the clock
  master: `SACR0` ENB | BCKD; `SADIV` 0x0C gives 48 kHz (system clock
  256 fs = 12.288 MHz), 0x0D 44.1 kHz; `SACR1` DREC turns recording off.
  `SADR` takes one stereo frame per write (left in the low half);
  `SASR0` TNF says the 16-entry FIFO has room. DMA request lines: receive
  2, transmit 3.

## Codec side (W)

Write-only registers: two bytes per write, register number (7 bits) and
value (9 bits). Playback set-up used by `rp-drv-wm8750`: reset (R15),
power (R25 VMID/VREF; R26 DACs and both output pairs), I2S 16-bit slave
(R7 = 0x002), 48 kHz from 12.288 MHz (R8 = 0), DAC unmuted (R5), DACs to
the output mixers (R34, R37 = 0x150), output volume (R2/R3 headphones,
R40/R41 speaker: 0x79 = 0 dB, 1 dB steps, below 0x30 muted; written at zero
crossings, the right channel latching both).

## Software (emulator-verified, device run pending)

- `drivers/pxa-i2c`, `drivers/wm8750`, `drivers/pxa-i2s` (with `Tone`, a
  fixed-point sine from a phase accumulator and a 65-entry quarter table).
- `rp-tone` (`cargo xtask tone`; until 2026-10-16 the loader's `tone`
  command, moved out in the loader diet: 3.5 KiB of the loader): finds the
  codec, streams 440 Hz for 500 ms at 48 kHz by DMA, logs how long it took
  (the codec's clock paces it) and the CPU's busy share, then waits 15 s for
  the headphone jack to change and plays 1000 Hz for 50 ms to the new output.
- Streaming (`rp_drv_pxa_i2s::stream`): DMA channel 1 loops an 8 KiB ring
  (two 4 KiB halves, 1,024 frames each, ~21 ms) into `SADR` (request line
  3, word-wide, 32-byte bursts); the CPU refills the half the engine has
  left, writes it back from the cache, and is free in between. Stops after
  the last frame has played; a ring that stops moving for 200 ms is an
  error, not a hang.
- Headphone jack: GPIO83 read each second, debounced over two reads; high
  is taken as plugged in (unconfirmed: `rp-tone` logs the level at start and
  each change, so a device run settles it). Plugged in, the speaker pair is
  muted and sound goes to the headphones; unplugged, back to the speaker.
  The log names the output.
- Not yet: the speaker amplifier, sample rates other than 48 kHz on the
  codec side.

## Recording (ADR-0032 S5; built 2026-12-17, device run pending)

**Dell's recording set-up** (`wavedev.dll` A08, static read 2026-12-17,
facts only; register meanings from the WM8750's field names as Linux's
`sound/soc/codecs/wm8750.c` carries them): register 25 = `(old & 0x15) |
0x0EA` (left input amplifier, left ADC, microphone bias on); register 23
|= `0x085`; register 8 = `0x020` (`SR` 10000: 44.1 kHz from 11.2896 MHz,
so Dell records at the session's rate); register 7 = `0x002`; register 32
= `0x030` (built-in: `LINSEL` LINPUT1, +29 dB boost) or `0x070` (headset:
LINPUT2, +29 dB); a third path writes register 33 = `0x090` (RINPUT3,
+13 dB, no bias); register 31 = 0; then the level control
(`FUN_02466314`): register 17 = `0x17F` (left, +30 dB most, -6 dBFS
aim), 18 = `0x080`, 19 = `0x032`, 20 = 0 (noise gate off), or the level
control off with a fixed input gain from a table.

**Ours** (`rp-drv-wm8750` `listen`, `rp-audio` `Audio::listen`): the same
inputs and boost; the level control aiming at **-12 dBFS** (6 dB more
room than Dell's) and the **noise gate on**, holding the gain below
-64.5 dBFS (Dell's gate is off, so its pauses rise to +30 dB of hiss);
register 23 left alone (only the left channel is read); **no rate change**:
playback and recording share the session's 44.1 kHz, so recording starts
with no I2S switch (the 645 ms rule never applies) and runs beside
playback. The I2S side (`rp-drv-pxa-i2s`): `SACR1` `DREC` cleared,
`SACR0` `RFTH` = 8, the receive FIFO by DMA on request line 2 into a
16 KiB ring (channel 6 in `dma_map` once the recorder is built, R832), position from `DTADR`
(`rp-hal-pxa27x` `DmaIntake`). Field positions checked against Linux's
`pxa2xx-i2s.c`: `RFTH` bits 15-12, `SASR0` `RNE` bit 1 and `ROR` bit 6,
`SAICR` at `0x18`.

## Device run (with the user there: it makes sound)

`cargo xtask tone` with headphones in (then pull them out while it waits):
the log names the codec's address (recording it here), the time matches
500 ms if the clocks are right, and the jack's level for in and out. Then,
for the speaker, the amplifier lines (GPIO82, CPLD 0x14 bit 3) one at a
time.

**First device run (P, 2026-10-16, `rp-tone`, `local/rp-tone-run1.txt`):
no sound.** With headphones plugged in: GPIO83 read **0** ("out"), so
either the jack reads low when plugged (the assumed polarity is wrong) or
GPIO83 isn't the jack; and **no codec answered on I2C** at 0x1a or 0x1b.
The emulator's run passes, so this is something about the board not yet
modelled. Candidates, to settle in this order: the I2C pins' alternate
functions (GPIO117/118 as Windows Mobile leaves them, read before ours),
the I2C unit's clock (CKEN), the codec's power or reset (a CPLD or GPIO
line Windows Mobile switches on with sound), and the codec's identity and
address on the X51v. Next step: a read-only probe image that reports the
pins' functions, CKEN and an I2C address scan, run once with sound playing
in Windows Mobile just before (HaRET) and once without.

## Dell's audio driver, static read (2026-10-17, facts only)

Source (D): `wavedev.dll` from the A08 ROM (`local/imgfs-a08`), disassembled
with llvm-objdump (`local/re/wavedev/wavedev.asm`). No code copied.

| Fact | Confidence | Evidence |
|---|---|---|
| The codec is on the PXA27x **standard I2C** unit (`IDBR` 0x40301688, `ICR` 0x40301690, `ISR` 0x40301698): AxDroid's bus is right | confirmed (code) | (D): the only I2C registers it touches |
| Its address is **0x1A**; register writes are two bytes (register << 1 \| value bit 8, then value bits 7-0), registers 0-42 (the WM8750's) | confirmed (code) | (D): the register-write routine passes 26 to the I2C write, refuses registers ≥ 43 |
| **GPIO82 is driven high for every codec I2C transfer and low after it**, inside a lock shared with another driver (`CI2C_Mutex_H`): a gate or switch on the codec's I2C lines (likely), **not** the speaker amplifier AxDroid named. Without it the codec can't hear the bus: the first device run's "no codec at 0x1a or 0x1b" | confirmed (code); its circuit role likely | (D): the transfer routine sets GPIO82 to 1 before START and to 0 after STOP, on success and failure alike |
| The I2C unit's clock (`CKEN` bit 14) is switched on before each transfer and off after it (on request) | confirmed (code) | (D) |
| Fast mode: `ICR` = 0x8060 (fast mode, unit enable, SCL enable); `ISR` cleared with 0x6F0 | confirmed (code) | (D) |
| ~~Headphone detect is GPIO96, low = plugged in~~ **Superseded (measured 2026-10-18):** GPIO96 reads 1 whenever audio is powered, plugged in or not; the jack is GPIO83 (table above). The static reading took the flag for the jack | superseded | `rp-wmaudio`, `rp-tone` runs 3-9 |
| The driver keeps DMA buffers or descriptors in the PXA27x's **internal SRAM** (0x5C038000-0x5C03E90C) and feeds `SADR` (0x40400080) | confirmed (addresses) | (D) |

**Device run 2 and 3 (2026-10-18 night, `rp-tone` quiet at level 20,
`local/rp-tone-run2/3-console.txt`): still no codec** with GPIO82 open, and
with GPIO117/118 confirmed in I2C mode (found: GPIO117 fn 1 out, GPIO118 fn
1 out, GPIO82 fn 0 out; GPIO96 read 0). So the gate alone is not enough;
the static read below found why.

**Power, from the same driver (static, 2026-10-18):**

| Fact | Confidence | Evidence |
|---|---|---|
| The driver changes CPLD bits through Windows Mobile's shared shadow (cpld.md): a set helper and a clear helper indexed by slot (3 = `0x14`, 7 = `0x1C`) | confirmed (code) | (D): the 10-way switches over `0xAC001320`-`0xAC001344`, compare-and-swap, then the register write |
| **CPLD `0x1C` bit 1 is the codec's power** (or its I2C side's): set on the driver's power-up path; cleared together with turning GPIO117/118 into plain outputs held low and a 15 ms wait, on power-down | likely (role inferred from the sequence) | (D): set at `0x02464a5c`, cleared at `0x024653cc` |
| **CPLD `0x14` bit 1 is the speaker amplifier**: set once when output starts, then a **70 ms** wait (an amplifier's settle), flagged so it isn't set twice | likely | (D): `0x02465678` |
| At hand-over both are **off** (`14=0008`, `1C=000C`: bit 1 clear in both): an unpowered codec can't answer, which fits every device run | confirmed (values) | cpld.md, `rp-handover` |
| On audio power-down Windows Mobile turns GPIO117/118 into plain outputs held low (function 0) and on power-up back to function 1 (I2C); on the X51v they were already function 1 at hand-over | confirmed (code + device) | (D) `0x02465380`; run 3 |

**Next device step (watched, one board bit per run):** set CPLD `0x1C` bit 1
through the shared shadow (`Cpld::adopt`), wait, look for the codec; put the
bit back as found at the end. Only if the codec then answers: a second run
that also sets `0x14` bit 1 (70 ms settle) for the speaker.

**Run (2026-10-18 ~10:00, `RP_TONE_LEVEL=20`, attended at the start):** CPLD
found `14=0008 1C=000C`; codec power on (`0x1C` bit 1), 50 ms settle;
GPIO117/118 function 1 outputs, GPIO82 function 0 output; GPIO96 read 1
(headphones out); **no codec answered on I2C at `0x1a` or `0x1b`** with the
gate (GPIO82) driven; power put back off; clean return to the loader, no
reset. A measurement, not a decision. Options for the user: (a) a longer
settle (500 ms) and the amplifier bit `0x14` bit 1 as well, one more board
bit, watched; (b) a read-only `rp-probe` from HaRET **while Windows Mobile
is playing a sound**, recording the CPLD, GPIO functions/levels and I2C/I2S
registers as Dell leaves them when audio works, then match exactly (no board
bit switched; best evidence); (c) a static read of what wavedev.dll does
between power-on and its first I2C write (clocks: `CKEN` for I2C/I2S, a
SYSCLK/MCLK the codec may need, the power I2C unit instead of the standard
one).

**Power-up order (static, 2026-10-18, option (c) above, from `wavedev.dll`
`0x02464A54`-`0x02464AF0`).** Windows Mobile never talks to the codec
before its master clock runs:

1. CPLD `0x1C` bit 1 on (slot 7, the shared shadow); 1 ms.
2. The I2S pins: GPIO28 (BITCLK) function 1 out, GPIO29 (SDATA_IN)
   function 2 in, GPIO30 (SDATA_OUT) and GPIO31 (SYNC) function 1 out,
   **GPIO113 (I2S SYSCLK, the codec's MCLK) function 1 out** (`0x02464654`).
3. `CKEN` bit 8 (I2S clock) on, through a helper keeping a shadow
   (`0x02467838`, `CKEN` at `0x41300004`).
4. `SACR1 |= 0x18` (record and replay held off), `SADIV = 0x0D`, then
   `SACR0 = 0x8805` (enable, bit clock driven, FIFO thresholds), polled
   until enable reads back (`0x024643F0`).
5. 1 ms; then the first I2C writes: **register 15 (reset)**, register 25
   (power management 1) = `0x1C2`; then 75 ms.
6. Then it reads GPIO83 (`GPLR2` bit 19) and GPIO96 (`GPLR3` bit 0, the
   jack).

**rp-tone run 1 did it the other way round:** it looked for the codec
(step 5) before the I2S pins were set or the controller ran (it starts
I2S only to play), so the codec had power but no MCLK on GPIO113, and its
I2S pins were whatever Windows Mobile left after powering audio down.
Likely the reason nothing answered (whether the WM8750's control
interface needs MCLK is not settled from here; Dell's order is the
evidence). **rp-tone now follows Dell's order** (pins, I2S running at 48
kHz, 1 ms, then the probe; `emu-tone` passes). The next owner-watched run
switches the same one board bit as run 1 (`0x1C` bit 1, already shown to
return cleanly); the pin functions are Dell's own and can't hold the bus.

**Run 2 (2026-10-18 ~17:00, `0ea7387`, watched, headphones in at low
volume):** CPLD found `14=0008 1C=000D` (bit 0 of `0x1C` now set, `000C`
in run 1: Windows Mobile booted in between; meaning unknown); codec power
on; I2S pins and the controller running first (SYSCLK on GPIO113), then 1
ms: **still no codec on I2C at `0x1a` or `0x1b`**; clean return. **GPIO96
read 1 ("out") with the headphones plugged in**: either the jack reads the
other way round, or GPIO96 isn't the jack (Dell's driver reads `GPLR3` bit
0 and `GPLR2` bit 19 = GPIO83 after power-up). A measurement. Ruled out
now: the power-up order and the codec's master clock. Options for the
user: (b) above, a read-only probe under Windows Mobile while it plays a
sound (recommended: no board bit, answers what Dell's state is when audio
works); (c) further static reading of the I2C path Dell's codec writes
take (`0x02467640`: which I2C unit, which address, which gate).

**Windows Mobile's working state, measured (`rp-wmaudio`, 2026-10-18 ~17:20,
two runs alike; log `local/wmaudio/rp-wm-audio-run1.txt`):** read-only,
while Windows Mobile played its own quiet tone (`waveOutOpen` returned 0
both times; testing by ear gave only a slight click, but the tone was far
too quiet to judge by ear: about -30 dB at 12.5% volume, a test-design
mistake, so this is no evidence that audio is broken under Windows Mobile).

| Fact | Confidence | Evidence |
|---|---|---|
| **The codec is on the standard I2C unit at address `0x1A`, and it acknowledges Windows Mobile**: the watcher caught `IDBR` `0x34` (address `0x1A`, write) then `0x32`, `ISR` `0x44` (unit busy, transmit empty, ACK) with GPIO82 (the gate) high during the transfer and low after | confirmed (device) | `rp-wmaudio` bus watcher |
| **Windows Mobile drives I2C in fast mode**: `ICR` `0x8061`/`0x8060` (bit 15 FM, 400 kHz; unit and SCL enabled); RetroPane's driver uses standard mode. The I2C clock (`CKEN` bit 14) is on only around transfers | confirmed (device) | same |
| Windows Mobile talked to the codec ~260 ms after opening the device (open at ~76 ms, the transfer at ~338 ms, just before the tone started); `rp-tone` waits 50 ms after power | confirmed (device; earlier transfers may have been missed: 1 kHz sampling) | same |
| While audio plays: CPLD `0x1C` `0x0D` -> `0x0F` (**bit 1, codec power: confirmed**), and for the speaker only CPLD `0x14` `0x08` -> `0x0A` (**bit 1, speaker amplifier: confirmed**); `CKEN` bit 8 on; I2S pins GPIO28-31 and 113 to their functions (`GAFR0_U` `0x591A851A`, `GAFR3_U` bit 1), `SACR0` `0x8805`, `SACR1` `0x08`, `SADIV` `0x0D` | confirmed (device) | snapshots "playing" |
| **The headphone jack is GPIO83, high = plugged in, valid only while audio is powered** (idle it reads 0 either way). **GPIO96 is not the jack**: it reads 1 whenever audio is powered, plugged or not (so `rp-tone`'s "headphones out" was GPIO96, wrongly read as the jack) | confirmed (device, both states) | snapshots with headphones in and out |
| Idle (audio off): `CKEN` `0x00D91AA3` (I2S, I2C, power I2C clocks off), CPLD `0x1C` `0x0D`, `0x14` `0x08` | confirmed | snapshot "start" |

**The decision is Windows Mobile's sound works on this X51v**
(2026-10-18): the codec and its wiring are good. **`rp-tone` run 3**
(standard and fast mode, ~50 and 300+ ms after power): no answer any of
the four ways, and **each probe took ~185 ms: the driver's timeout, not a
refusal** (an absent device is refused within a millisecond). So
RetroPane's I2C controller never finished its first byte: the fault is on
our side of the bus (the controller, its pins, or the lines held), not
the codec. GPIO83 read 0 with headphones in while powered: the jack line
is likely the codec's own jack-detect output, valid only once Windows
Mobile has set the codec up. Next run logs the bus lines (`IBMR`), the
controller's registers and each failure's kind and time, first with the
codec unpowered.

**SOUND WORKS (2026-10-18 ~18:00, `rp-tone` run 6, owner listening).** The
cause was ours: the I2C driver checked for the codec with an address-only
transfer. The X51v's controller never finishes a byte sent with START and
STOP together (runs 2-4: every probe timed out, 92 ms, while a START alone
was answered in ~120 us), and after an acknowledged address a master abort
left SCL held low (run 5). Fixed as a class (`pxa-i2c`: address-only writes
refused as `Unsupported`, STOP only with the last data byte, a controller
left busy is reset; the WM8750 found by its reset write, as Windows Mobile
starts; guard tests and mutants; the fork's I2C model does the same). Run
6: the codec acknowledged at `0x1a` in standard and fast mode, 1 ms and 300
ms after power (neither speed nor timing mattered); 440 Hz for 514 ms to
the headphones by DMA, CPU 0% busy; the user unplugged and GPIO83 went low;
the speaker amplifier (CPLD `0x14` bit 1, 70 ms) on and 1000 Hz on the
speaker; both board bits put back.

**I2S must stay on through a session (2026-10-18, owner listening).**
With `play` switching I2S off after each note, every note after the first
stalled (run 7, twice): the DMA channel never left its first descriptor
and the I2S FIFO sat full (level 15), so no samples left the controller.
One change each in run 8: the next note **at once: stalled; after 200 ms
off: played; at once after an I2S reset: stalled**. A DMA halt that
waits for the channel's stop (added the same day, kept: a correct start)
didn't change it. Windows Mobile never switches I2S off between sounds
(`SACR0` `0x8805` even after the device closes: `rp-wmaudio`). With I2S
started once and stopped once at the end, **all six notes played**, three
to the headphones and three to the speaker (run 9). Design rule for the
OS's audio service: I2S on for the whole session, off only when audio
powers down after an idle time, as Windows Mobile does.

**How long I2S ignores a switch-on (2026-10-18, `RP_TONE_I2S_GAPS`, no
codec, no board bit):** I2S stopped (DMA first, then `SACR0` = 0), left off
0-500 ms, switched on again, the DMA timed to its first move. The tries
alternated: every other one moved at once (`SACR0` `0x805`); in the
others **`SACR0` read 0 (the switch-on write was ignored)** and the DMA
moved only ~645 ms after the stop whatever the gap (0 ms off: 645; 50:
595; 150: 495; 300: 345). The working tries followed a failed one (I2S
really off well over 645 ms). So: **after I2S is switched off, a write
switching it on within ~645 ms is dropped**. Run 8's "200 ms off plays"
followed a failed try. `PxaI2s::start` now reads `SACR0` back and reports
a dropped switch-on; the OS keeps I2S on through a session.

**The audio service's S1 core (2026-10-18, `services/audio`, ADR-0032;
emulator-verified, device run pending):** 44.1 kHz on both sides
(`SADIV` `0x0D`; the codec's `SR` = 10000, register 8 = `0x020`, from the
datasheet's table as the emulator's model has it); power-up and power-down
in one order each, everything put back on any failure; the I2S restart
guard (700 ms); the jack by GPIO83's edge latch (`GEDR`, both edges),
debounced 50 ms while up. **Found in the emulator and fixed:** switching
the codec off with headphones in drops GPIO83 (it reads high only while
powered), so the latch catches an edge of our own making; the service
clears it at power-down. Because of the same rule, **a jack change while
audio is off most likely makes no edge at all** (Windows Mobile measured:
GPIO83 reads 0 idle, plugged or not): the next power-up reads the jack
anyway. `rp-audio-s1` (`cargo xtask audio-s1`) is the guided device run:
three notes, the jack while up and while down, the guard, and GPIO83
sampled 0/25/75/150 ms after set-up (Dell's driver waits 75 ms: copied
until measured).

**S1 device run 1 (2026-10-18 night, `rp-audio-s1`, owner listening,
headphones in at the start; log `local/rp-audio-s1-run1.txt`).** A
measurement, not a decision:

- **GPIO83 read 0 with the headphones in, at every power-up**: 80 ms
  after the codec's supply, and 0, 25, 75 and 150 ms after its set-up,
  three power-ups alike. So the jack read at power-up (Dell's 75 ms,
  copied) **routed to the speaker while headphones were in**. The line read
  1 later (18.9 s after power, after an edge, during the "plug in" prompt),
  and the service re-routed to the headphones then.
- While audio was off, an edge **did** come during the "unplug" prompt
  (the latch reported it); whether that was the unplug or the line's late
  fall after power-down is not settled by this run.
- The restart guard: down, then straight back up waited 700 ms; the note
  after it played (the X51v's 645 ms rule handled on the device).
- 44.1 kHz: 44,100 frames in 1,016 ms by DMA, each of six notes (1 s plus
  the ~15 ms start and stop seen at 48 kHz too); CPU 0% busy.
- Clean return; both board bits put back as found (`14=0008 1C=000D`).
- **Testing by ear gave nothing in the headphones**, although the log sends one
  note (660 Hz) to them after the re-route. Unlike `rp-tone` run 9 (48 kHz,
  heard on both outputs), this run set both sides to 44.1 kHz: what was heard
  from the speaker, and what was done at each prompt, is being asked.

So the jack line becomes valid much later than 150 ms after set-up (or
only after something Dell's driver does that ours doesn't). Options, for
the user: (a) a run that samples GPIO83 every 20 ms for 3 s after set-up,
headphones in, to find when it rises; (b) a static read of which codec
registers Dell's driver writes before it reads the jack (a jack-detect
enable such as the WM8750's headphone-switch bits, register 24, would
explain "valid only once set up"); (c) until settled, the service's
power-up keeps both outputs muted until the jack line has been stable for
a measured time. (a) and (b) can be combined; (b) needs no device.

**Dell's start-up, read again after run 1 (static, `wavedev.dll`
`0x02464AA8`-`0x02464BC4`, facts only):** codec reset; **register 25 =
`0x1C2`** (VMID on its 5 kΩ fast-start divider, VREF, mic bias); **75 ms**;
GPIO83 read (`GPLR2` bit 19), then GPIO96 (`GPLR3` bit 0); register 25 =
`0x0C2` or `0x0C0` (the 50 kΩ playback divider, mic bias by GPIO96);
register 16 = `0x080`, register 24 = `0x008`. RetroPane wrote `0x0C0` at
once (the slow divider), which fits run 1's jack line staying low for
seconds. **Changed for run 2:** `0x1C0` at set-up, the jack read 75 ms
later, then `0x0C0`; and GPIO83 sampled every 50 ms for 1 s after
power-up. Registers 16 and 24 are not written yet (their meaning to be
read from the datasheet before copying them).

**S1 device run 2 (2026-10-18 night, `rp-audio-s1` with VMID's fast
start, owner listening, fixed steps; log `local/rp-audio-s1-run2.txt`).**
A measurement, not a decision:

- **The jack read right at every power-up** (80 ms after power, 75 ms after
  set-up): 1 with headphones in (steps 1 and 4), 0 with them out (step 3);
  GPIO83 steady over the next second (every 50 ms). With run 1's slow
  divider it read 0 with headphones in: **VMID's fast start is what makes
  the line valid in time.**
- Step 2 (pulled out while up): the edge latch re-routed to the speaker
  after the debounce.
- **A plug-in while audio was off did make an edge** (step 4: the latch
  reported it). So the jack line is not simply "low whenever unpowered" on
  the board; run 1's open question is answered: edges do come while off.
- The guard: 700 ms, then the note was sent.
- **Testing by ear gave steps 1 and 4 in the headphones as expected, but
  only one note on the speaker across steps 2 and 3**, where the log sends
  two (step 2's 660 Hz right after the re-route, the amplifier on 70 ms
  before; step 3's 440 Hz right after a fresh power-up, the amplifier
  switched off at the power-down and on again ~0.9 s later, 70 ms before the
  note). Both streamed in full (44,100 frames in 1,016 ms). Which one was
  silent is being asked; the amplifier's real settle after a quick off-on is
  the first suspect (Dell's driver sets it once and never cycles it
  quickly).
- Clean return; both board bits put back as found.

**S1 device run 3 (same image, the user keeping the headphones out
through step 3; log `local/rp-audio-s1-run3.txt`):** the log matches run
2 line for line (the jack right at every power-up, both speaker notes
streamed in full); **the user again heard only one of the two speaker
notes** in steps 2-3. Next: a diagnostic run on the speaker only, one
numbered test per candidate (the amplifier switched off and on quickly,
with 70 ms and longer settles; the power-down and straight back up).

**Speaker amplifier diagnostic (2026-10-18 night, `rp-audio-s1` built
with `RP_AUDIO_AMP_TEST`, owner listening, headphones out; log
`local/rp-audio-s1-amptest1.txt`).** Five numbered notes on the speaker,
all streamed in full. **Testing by ear gave tests 2-5 and not test 1.**
A measurement, not a decision:

| Test | What came before the note | Heard |
|---|---|---|
| 1 | The first power-up of the run; the amplifier switched on for the first time since Windows Mobile left it off (`14=0008`), 70 ms, then 1 s of jack sampling: on for ~1.1 s before the note | **no** |
| 2 | The amplifier off 0.9 s, on, 70 ms | yes |
| 3 | Off 0.9 s, on, 500 ms | yes |
| 4 | Off 3 s, on, 70 ms | yes |
| 5 | Audio down and straight back up (the amplifier off ~1 s) | yes |

~~So **the first speaker sound after the amplifier has been off a long time
is lost** (more than ~2 s from its switch-on, the note included), while it
comes back at once after being off for up to 3 s. It fits runs 2 and 3 too:
their missing speaker note was step 2's, the run's first sound on the
speaker. A slow first start (a bias or bypass capacitor charging, or the
amplifier's own soft start) is the likely cause; Dell's 70 ms settle
doesn't cover it. Options for the user: (a) a timed run from cold (the
amplifier switched on, then short numbered notes every 0.5 s for 5 s) to
measure how long the first start takes; (b) a static read of whether
Windows Mobile keeps the amplifier on longer, or switches it on earlier,
than its 70 ms wait suggests; (c) design: the service switches the
amplifier on at power-up whenever the speaker may be used, early enough to
cover the measured start, and keeps it on while audio is up.~~ **Wrong:
disproved by the timing run below.**

**Amplifier timing run (2026-10-18 night, `RP_AUDIO_AMP_TIMING`, log
`local/rp-audio-s1-amptiming1.txt`):** from a cold start (minutes after the
last run), 20 beeps of 150 ms at 660 Hz, one every 0.5 s, the first 72 ms
after the amplifier came on. **Testing by ear gave all 20.** The amplifier
starts within 72 ms; there is no slow cold start. Looking at every run again,
**every unheard speaker note was 440 Hz**, the lowest pitch played on the
speaker (amplifier test 1; runs 2-3's step 3, so their missing note was step
3's, not step 2's), while 523-880 Hz were always heard. The likely cause: the
small speaker gives little output at 440 Hz, too little to hear at level 60.
Testing by ear gave 440 Hz in the headphones (runs 2-3, step 1's first note)
at the same level, so it isn't the listener's hearing. **But the user rejects
(2026-10-18): 440 Hz isn't low, and a speaker this size should still make it
audible. Status: **broken** (the rule: broken until a test shows every sound
playing as it should; S1 is not passed);** the pitch pattern is a lead, not a
cause. Next: an A/B run that changes one thing at a time (440 Hz and 660 Hz
alternating with nothing else changed, then each after a power-down and up,
then 440 Hz at full level). A measurement, not a decision; to confirm it, a
run of numbered notes at falling pitches (e.g. 1000 down to 220 Hz) on the
speaker, the user naming the lowest heard. If confirmed, nothing in the
service is wrong; it bears on A4's speaker tuning (ADR-0032).

**Dell's speaker amplifier policy (static, `wavedev.dll`, facts only):**
switched on (CPLD `0x14` bit 1, through the shared shadow) when output
starts on the speaker, then **70 ms**; a flag keeps it from being set
twice (`0x02465654`-`0x02465684`). A worker thread waits on two events
(`0x02465F38`): "playing on the speaker" (the wait becomes infinite: the
amplifier stays on) and "stopped or headphones" (a **500 ms** timer); when
the timer runs out the amplifier is switched off (`0x02465FA0`). It is
also switched off in the audio power-down (`0x02464C4C`, after the DAC
mute and register 26 = 0). Nothing waits longer at a cold start, so
Windows Mobile may lose the start of its first speaker sound after a
long quiet spell too (not checked).

**A/B run (2026-10-18 night, `RP_AUDIO_AB_TEST`, run twice; the user
wrote down each test in the second: logs `local/rp-audio-s1-ab1.txt`,
`-ab2.txt`).** Speaker only, one change per test, every note streamed in
full:

| Test | Note | Level | Power cycle first | Heard |
|---|---|---|---|---|
| 1, 3 | 660 Hz | 60 | no | yes |
| 5 | 660 Hz | 60 | yes | yes |
| 2, 4 | 440 Hz | 60 | no | **no** |
| 6 | 440 Hz | 60 | yes | **no** |
| 7 | 440 Hz | 100 | no | yes |

**Proven:** the power cycle makes no difference; pitch and level together decide it: 440 Hz at level 60 (the codec's output 30 dB below full) is inaudible on the speaker, 660 Hz at the same level is heard, 440 Hz at
full level is heard. **Not proven:** why 440 Hz comes out so much weaker: the speaker itself, or RetroPane's codec set-up (Dell's driver writes registers 16 and 24, which RetroPane doesn't; their meaning unconfirmed).
**Status then: broken, S1 not passed** (passed by hand on 2026-10-19, the speaker's weak low notes being its hardware's: the Windows Mobile run and the measured response below). Options for the user: (a) the same two
notes played by Windows Mobile through its own driver at a known volume (a read-only probe like `rp-wmaudio`): if Windows Mobile's 440 Hz is heard where ours isn't, our set-up is missing something; (b) the A/B test
repeated with Dell's register 24 value, then register 16's, one per run; (c) a sweep of numbered pitches at one level to map the speaker's response.

**Windows Mobile plays the same notes (2026-10-18 night, `rp-wmtones`,
option (a); log `local/wmtones/rp-wm-tones-run1.txt`, three runs).** The
A/B notes (44.1 kHz, amplitude 12000) through Dell's own driver, at
Windows Mobile volumes 100/50/25/12% (set and read back exactly), the
system volume turned all the way up, at a distance from the noisy PC,
headphones out. **Owner: 660 Hz heard at every volume (tests 1, 3, 5, 7);
440 Hz heard only at 100% (test 2); at 50%, 25% and 12% (tests 4, 6, 8)
no tone, only a slight static click.** The speaker amplifier was on for
every note (CPLD `0x14` = `000A`) and the codec powered (`0x1C` bit 1).
So **Dell's driver shows the same pattern as RetroPane's**: on this
speaker, 440 Hz needs about full level to be heard while 660 Hz is heard
far below it. A measurement; whether this counts as acceptable is the
call (it stays until the decision is otherwise). Note: RetroPane's
earlier runs were heard near the noisy PC; the quieter room matters for
faint notes.

**The finding (2026-10-18 night):** listening with the Axim held right to
the ear in a quiet room (away from the PC's fans), under stock Windows
Mobile, 440 Hz at 50% volume and below did not play: **the speaker does
not work properly for low notes.** Since Dell's own driver shows it the
same way as RetroPane's, the fault is in the speaker hardware (this unit's
speaker, or the model's), not in RetroPane's audio software. A replacement
speaker is the hardware fix; the audio service's speaker tuning (ADR-0032
A4) can only make the most of what the speaker gives.

**Speaker response, measured (2026-10-18 night, `RP_AUDIO_SWEEP`, run 2;
logs `local/rp-audio-sweep1/2-log.txt`).** RetroPane at full level (codec 0
dB, amplitude 12000 of 32767), speaker only, the phone sound meter ~2 cm
from the grille, out of the dock in a quiet room; 3 s per pitch, every note
played in full:

| Pitch (Hz) | 2000 | 1500 | 1000 | 800 | 660 | 523 | 440 | 330 | 262 | 220 |
|---|---|---|---|---|---|---|---|---|---|---|
| dB (meter) | 112.2 | 111.9 | 106.4 | 101.2 | 95.2 | 85.3 | 77.3 | 73.5 | 63.6 | 58.3 |
| vs 2 kHz | 0 | -0.3 | -5.8 | -11.0 | -17.0 | -26.9 | -34.9 | -38.7 | -48.6 | -53.9 |

The output is flat from 2 to 1.5 kHz and falls steeply below about 1.5 kHz:
roughly 20 dB per octave from 1 kHz down (1 kHz to 523 Hz: -21 dB). **440 Hz
comes out ~35 dB below 2 kHz and 18 dB below 660 Hz.** At level 60 (the
codec 30 dB lower) that puts 440 Hz near the room's noise and 660 Hz well
above it, matching every listening test. (The room's reading, NOTE 0, wasn't
taken, so the lowest readings may include the room's noise; phone meters
aren't calibrated, so the differences between pitches count, not the
absolute dB.) Whether this response is this unit's fault or the model's
design is not settled without a second X50v/X51v; the user judges the
speaker faulty for low notes. **Pending: the X50v (on its way) gets the same
sweep** (likely the same speaker part); its numbers beside these settle
"this unit" or "the model". For the speaker tuning (ADR-0032 A4): the useful
band starts around 600-800 Hz; below ~500 Hz the speaker gives almost
nothing at any level.

**S1 passed (2026-10-19).** The jack, the power order (VMID fast
start) and the I2S guard work on the device; the headphones play every
note; the speaker's weak low notes are the speaker's (the same under
Windows Mobile; the X50v will be compared). Carried forward:
`rp-wmpower`, the idle-power measurement.

**Idle audio power, measured under Windows Mobile (2026-10-19, `rp-wmpower`,
on battery, screen on with the backlight timer off, headphones out; log
`local/wmpower/rp-wm-power-run1.txt`, run 2 complete; run 1 stopped after
the backlight switched itself off).** Windows Mobile's battery current
(`GetSystemPowerStatusEx2`), 40 s phases, means of the last 30 s:

| Phase | Sound chip (CPLD `0x1C` bit 1), amplifier (`0x14` bit 1) | mA |
|---|---|---|
| A1, A2, A3: device closed | off, off | 245, 308, 307 |
| B1, B2: open, playing silence | on, on | 257, 343 |
| C1, C2: open, nothing written | on for 2 s, then off; amplifier off | 289, 264 |

- **An idle powered audio path costs roughly 10-35 mA** (B against the A
  phases around it), against ~250-310 mA for the whole Axim with the
  screen on: about 4-12%. The gauge's reading swings ±50 mA second to
  second, so this is a range, not a number to three figures.
- **Windows Mobile powers the codec down about 2 s after the last sound**
  (C phases: `0x1C` bit 1 on at the open, off 2 s later, the device still
  open), while it keeps I2S running (`rp-wmaudio`: `SACR0` `0x8805` after
  the device closes). So Dell saves the codec's power without ever
  meeting the I2S restart rule: only the codec goes down. (ADR-0032 R5
  said Windows Mobile keeps audio up while awake: corrected.)
- Battery 95% to 90% over the run, ~4.0 V steady.

A measurement, not a decision; the options are in ADR-0032 R5.

**S1b, the codec's sleep, on the device (2026-10-19, `RP_AUDIO_SLEEP`, owner
listening, speaker; log `local/rp-audio-sleep1.txt`).** Five sleeps, each
5.0 s after the last sound, **I2S still running every time**; every wake
from sleep took **152 ms** (the codec's start-up: VMID charge and the
amplifier), with no I2S restart and no guard wait. Test 2 (a sound with no
touch first) was sent 152 ms after it was asked for; on the three taps the
codec woke as the stylus landed and **each click started 0 ms after the
lift** (taps held ~0.5-0.6 s). **Testing by ear gave all five (two notes,
three clicks; the clicks are 150 ms beeps, test tones for timing, not UI
sounds).** Both board bits put back. **S1b passed by hand (2026-10-19).**

**The mixer (S2, ADR-0032, built 2026-10-19; device run pending).**
Measured on the host (`services/audio` tests, the targets a few dB inside
these):

| Resampler, a 20000-amplitude sine to 44.1 kHz | Result |
|---|---|
| THD+N, 1 kHz from 8 / 11.025 / 22.05 / 32 / 48 kHz | -85 / -88 / -90 / about -85 / -85 dB |
| THD+N, 5 kHz from 22.05 kHz; 10 kHz from 48 kHz | -83 / -82 dB |
| Images (upsampling: a tone at f makes one at fs - f) | -69 to -74 dB |
| 48 kHz: 15 kHz / 19 kHz kept | 0.0 / -3.6 dB |
| 48 kHz: 23 kHz (above 22.05 kHz) folded to 21.1 kHz | -26 dB |
| Gain at 1 kHz, every rate | within 0.1 dB |

The chain: a lone 44.1 kHz stream at full volume comes out bit-exact;
silence stays silent; dither is triangular, +-1 LSB, unbiased; the
speaker's high-pass is -3 dB at 300 Hz, about -1.2 dB at 440 Hz, -20 dB at
100 Hz, flat at 2 kHz; an overload 6 dB over full scale is held 0.5 dB
under it from the tone's second period on, with no clip after its first;
a 100 Hz overload holds the gain steady (no ripple inside the note).

**`emu-audio-s2` (emulator, 2026-10-19; emulator CPU and timing, not the
device's):** the two test-1 notes (22.05 kHz, then 48 kHz, the second
placed to start where the first ends, and it did, to the frame) recorded
at 879.9 and 880.6 Hz over 1.983 s; three taps clicked 6.3-7.0 ms after
the pen landed, with music mixed up to 245 ms ahead; 12 timed clicks 6.6 ms
on average, 7.0 at worst; music alone ~10 wakes a second (the timer's and
the program's write), with clicks ~132 (the mixer's 15 ms interval plus the
music program writing smaller pieces more often); the mixer's CPU share
0.8-1.4% at 44.1 kHz, 3.0% from 22.05 or 11.025 kHz mono, 7.1% from 48 kHz
stereo; the limiter rode test 6A's overload (7489 blocks limited, 0
clipped), half volume untouched; no late wake, no stream run dry, no lap
lost over the run. The emulator's DMA ran 42.9-45.3 thousand frames a
second against its OS timer (its pacing, not a measurement of the link).

**S2 on the device, measurement runs (2026-10-19 night, unattended,
level 0 so nothing was heard; `RP_AUDIO_LEVEL=0`, the last ones
`RP_AUDIO_QUICK=1`; logs `local/rp-audio-s2-night*.txt`).** The
listening run is still to come; these are numbers only.

- **The core runs at 624 MHz** while the images run (`CCCR` `0x02000310`,
  `CLKCFG` `0xB`, the cycle counter agrees: 623,999 kHz).
- **The link runs at 44,317-44,319 frames a second** against the OS timer,
  in every test (4-90 s windows, the DMA position read fresh at both ends),
  not 44,100: **+0.49%, about 8.5 cents sharp**. Windows Mobile uses the
  same `0x0D`, so stock playback has the same offset.
- **Every `SADIV` setting measured** (the bench mode: I2S and the DMA only,
  no codec power, no sound; 5 s each against the OS timer): `0x0C` (48 kHz)
  **47,795** (-0.43%), `0x0D` (44.1 kHz) **44,317** (+0.49%), `0x1A` (22.05
  kHz) **21,959** (-0.41%), `0x34` (11.025 kHz) **10,978** (-0.43%); the
  undocumented `0x0B` and `0x0E`-`0x10` give 21,959, as `0x1A`. So the
  field picks among fixed settings (13/12 apart would be +8.3%; 47,795 /
  44,317 is +7.8%), the 48 kHz family runs 0.4% flat and 44.1 kHz 0.5%
  sharp, and **no setting is exact**. The OS timer's own error moves all of
  them the same way; the opposite signs are the dividers'. (An hour earlier
  this page said `0x0C` was exact: a calculation from an assumed 147.456
  MHz clock, not a measurement; corrected by this one.) A measurement for
  ADR-0032 A1, the to weigh (the options are in the ADR).
- **The mixer's cost, cycles per output frame** (the cycle counter around
  each wake; first night run, then after the optimisation the same night):

  | Stream | First | Optimised |
  |---|---|---|
  | 44.1 kHz stereo (no filter) | 439 | 174 |
  | 44.1 kHz stereo, speaker filter | 611 | 339 |
  | 22.05 / 11.025 kHz mono | 2,291 / 2,369 | 431 / 429 |
  | 48 kHz stereo | 5,473 | 669 |

  At 624 MHz, 174 cycles a frame is 1.2% of the CPU; 669 is 4.7%. (The
  emulator's figures were 3-6 times too low: its CPU isn't the PXA's.)
- **Click latency on the device:** 11 clicks over music, the first sample
  6.1 ms after the write on average, 7.4 ms at worst; the two-rate notes'
  second started exactly where asked.
- **Wakes:** music alone 10.3 a second (the timer and the program's
  write); with clicks every half second 127.6 (the 15 ms interval and the
  music program writing smaller pieces more often).
- **Found: drawing a console line takes up to 98 ms** (scrolling), and the
  test image drew while the mix had only its low-water lead left: six late
  wakes, each a lost lap (a stall longer than the ring). The image now
  wakes the mixer just before it draws; then 0 late, 0 laps lost. (The audio
  host will have its own thread; a single-threaded program stalling the
  mixer is the image's, but the console's cost is worth knowing.)

**The audio DMA stopped and restarted while I2S runs (2026-10-19 evening,
ADR-0032 A6's bench: `rp-tone` built with `RP_TONE_DMA_RESTART`, no codec, no
I2C, no board bit; log `%TEMP%\a6-device.log`, copied to
`local/rp-tone-dma-restart.txt`).** I2S on at 44.1 kHz (`SADIV` `0x0D`); a
transfer of 160 KiB of silence, eight descriptors longer than the channel's
32-descriptor chain, so the channel stops at the chain's STOP link
(byte 131,072) while nothing polls; left stopped 0, 1, 10, 100 and
1,000 ms, three tries each; restarted as ADR-0032 A6's option B would
(`DDADR` at the next descriptor, then `RUN`, the request line kept mapped).

- **Every restart worked, 15 of 15:** the stop came at the chain's end every
  time, the transfer finished, and `SACR0` read I2S on throughout. The 645 ms
  rule is about switching I2S on; it doesn't touch a DMA-only restart.
- **How long a restart takes:** the restart itself (the poll that writes
  `DDADR` and `RUN`) 4-16 us; the first move **8 us** after it once the FIFO
  has emptied (every stop of 1 ms or more). Restarted at once (0 ms), the
  first move came 168-172 us after the restart: the FIFO was still playing
  its last 16 frames, and the engine is asked for more only when the FIFO
  falls to its threshold (8 frames, ~180 us at 44,317), so there was no gap
  at all.
- **`SASR0` bit 5 (`TUR`, transmit underrun) sets when the FIFO runs dry
  and stays set** (`0x24`: `BSY` and `TUR`; `0x2D` while the FIFO waits
  for data: `TNF`, `TFS`, `BSY`, `TUR`). The first stop, restarted before
  the FIFO emptied, read `0x04` (no underrun). `TUR` doesn't stop a restart:
  nothing needs clearing. (`SAICR` bit 5 clears it, PXA27x manual; not
  needed.)
- Still not known (no codec on this bench, nothing to hear): what I2S sends
  on the wire while the FIFO is empty (zeros or the last sample held:
  ADR-0032 A6 lists both cases).

**ADR-0032 A6's listening run (2026-10-19 night, owner listening;
`rp-audio-s2` built with `RP_AUDIO_E3`, speaker, log
`local/rp-audio-e3-run1.txt`).** Measured; the verdict by ear is
pending:
- **A, the mixer stalled 400 ms mid-scale:** one late wake; the ring's
  engine stopped at the mix's end and stood stopped 325 ms (the stall began
  ~180 ms after the last wake, so ~64 ms of mix was left: 400 - 64 - the
  end piece's silence), then started again; nothing failed. (The log's
  "the mix 244 ms ahead" is the lead at the last wake, not at the stall.)
- **B, five wakes forced inside the end's piece (the race):** all five
  recognised from `DDADR` (STOP set, the next piece's address kept: a
  device fact, now proven) and restarted at once; the engine stood stopped
  **0 us** each time (criterion 1 ms); no late wake, nothing failed.
- Mixer CPU 2.5-3.2%; the DMA ran at 44,319 frames a second in B (no
  stop), 39,963 in A (its window holds the stop).
- Run 1's start screen asked for headphones (the S2 prompt), which threw
  the user off; the headphones are broken (a new pair the next day), so
  run 2 was speaker only, with an E3 prompt of its own and the stall
  started straight after a wake.

**Run 2 (log `local/rp-audio-e3-run2.txt`), the user by ear** (no click
mentioned). Measured: A, the engine stopped 224 ms and restarted, nothing
failed; B, five races, 0-9 us stopped, nothing failed. Two things in the
log to work out, neither in the ring: in A the scale's stream **ran dry
once** just after the gap, and its write pattern made it count as
**interactive** (45.8 wakes a second, the 35 ms lead) after the stall; in
B **one late wake** came from the test's own forced wait overshooting the
mix's end.

**S2 listening runs (2026-10-19 morning, owner; logs
`local/rp-audio-s2-listen2.txt`).** Run 1: the headphones came out during
test 5A, so 5A-5C played on the speaker; run 2 went as planned (out at test
6). Both: 0 late, 0 dry, 0 clipped, 0 laps lost; taps clicked 5.0-7.2 ms
after the pen landed, timed clicks 6.3-6.5 ms on average (7.8 at worst);
the link 44,317-44,319 frames a second; at level 60 with the speaker filter
the mixer took 184-845 cycles a frame. **The user: every test passed.**
Sound came from one earbud only: the earbuds' fault (one side under Windows
Mobile too). 6B (half volume) sounded as loud as 6A: as designed (6A's two
full parts are limited to just under full scale, 6B's sum peaks at ~92%
unlimited, ~0.5 dB apart); the screen's label didn't say so (fixed: it does
now). **S2 passed (2026-10-19).**

**What the device run measures** (`rp-audio-s2`, each test's RESULT line):
wakes a second, the mixer's CPU share per source rate, how far ahead it
mixed, rewrites, late wakes, streams run dry, clips and limited blocks,
and **the DMA's real rate against the OS timer** (A1's open question: how
close `SADIV` `0x0D` is to 44.1 kHz). The user listens for: the two notes
at the same pitch (tests 1), clicks as the pen lands (2), clean steady
music (3-5, headphones), crackle in 6A against 6B and 7B against 7A
(speaker).

**Dell's sound settings (`wavedev.dll` `0x02466804`, read 2026-12-25).** Nine
bytes, kept in the registry and set at once by the control codes below, in
this order: `RecLevel`, `AgcEnable`, `ToneEnable`, `Bass`, `Treble`, `3D`,
`SuperBass`, `HpVol`, `ReceiverVol`.

| Setting | What the chip gets |
|---|---|
| Recording level, 0-6 (automatic off) | input gain `0x1C, 0x21, 0x26, 0x2D, 0x33, 0x39, 0x3F`: +3.75 dB to +30 dB |
| Automatic level | register 17 = `0x17F`, 18 = `0x080`, 19 = `0x032`, 20 = 0 |
| Bass, treble, 0-8 | `0xF` (off), then `0xE` down to 0: 9 steps |
| 3D, 0-8 | depth 0 to 15 (register 16) |
| Volume, 16 steps | headphones `0, 0xC3` to `0xFF`; the speaker about 7 dB lower; with the headset amplifier another 9 or 12 steps down |

**Dell's private equalizer controls (2026-10-18, from X50Mix, read only):**
`WAV1:` control codes `0x1D2000` (set) and `0x1D2004` (get), a 9-byte
block each, handled by `wavedev.dll` `0x02463E54`; the hardware is the
WM8750's bass/treble (tone) controls. The CE personality's `WAV1:` must
answer them for X50Mix and anything else that uses them
(docs/design/apps-and-packs.md §6b).

Remaining difference between Windows Mobile's working transfer and
`rp-tone`'s unanswered one: the I2C speed (fast vs standard) and the wait
after power (~260 ms vs 50 ms). Next run (watched): each alone, then
both, in one run (one variable per try).

**What changes:** `rp-drv-wm8750`'s caller raises GPIO82 (as an output)
around each codec write and lowers it after, as Windows Mobile does (never
leaving it high: the line is shared with another device, the lock's other
user unknown); the jack is GPIO96, low = in. The speaker amplifier's line
is open again (GPIO82 was AxDroid's guess; CPLD 0x14 bit 3 remains a
candidate). The emulator's codec answers without GPIO82: add the gate to
the fork's model (docs/hw/emulator.md).

## The headset's button (D, code, 2026-12-25; not yet run by us)

GPIO96 is two things: with a headset in, low at rest means a microphone on the
plug (above), and its edges (SYSINTR 39) are the button on the cord.
`wavedev.dll` believes a change after 50 ms and sends the key `0xCA` down and
up, with two named events, only while the jack (GPIO83) is in. The jack itself
is given 500 ms to settle. **For us:** both levels are valid only while the
codec has power, so the button can be heard only while something plays or the
codec is kept awake. Our codec sleeps 5 s after the last sound, which left a
song paused from the cord with no way back from the cord; since 2026-12-26 a
press keeps it awake for ten minutes, until the plug is pulled or the device
is turned off (`rp_drv_switches::Heard`; not yet run on the X51v).

## Dell's mixer, read with REA (`wavedev.dll` A08, 2026-12-27)

Facts only; from the six mixing loops (0x02462860 to 0x0246301C) and the tone filter 0x024622A4.

- **Every stream goes through the same loop, its own rate or not:** the sample is worked out between two
  neighbors on a straight line with 8 bits of fraction, then multiplied by a 16-bit volume.
- **It is added straight into the 16-bit buffer the engine plays,** cut at full scale. Nothing is kept wider,
  so two loud streams together clip.
- **Nothing is done for the speaker:** no filter for the notes it can't play, no limiter, no dither.
- One filter of 30 steps for treble and bass runs a sample at a time, only when the user has set it.
- **So Dell's 1.3% of 624 MHz is 184 cycles a frame** at 44,100 frames a second. That is the figure
  to beat with ours, which also filters, limits and dithers: about 223 worked out since the one
  channel speaker path (78 the add, about 80 the chain, 65 handing it over).
