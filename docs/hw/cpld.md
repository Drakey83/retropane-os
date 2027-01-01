# X51v board CPLD

> Spec v0.2, 2026-10-12. Facts only, per [`../CLEANROOM.md`](../CLEANROOM.md).
> **Sources:** (C) AxDroid board and Wi-Fi glue code (working on X50/X51
> hardware in 2010); (A) strings in Dell's `AximSDK.dll` from the user's
> ROM; (D) **Dell's Windows Mobile 6.1 drivers** (ROM A08, the device),
> analysed locally for which CPLD bits each driver switches and in what
> order (no code from them is in this repository); (P) RetroPane runs on
> the X51v.
>
> As far as we know this is the first public map of the X50/X51 CPLD
> beyond AxDroid's Wi-Fi and SD bits. The 2005-2009 handhelds.org Linux
> port never found the CF slot's power, and no public port ever made the
> CF slot work.

The X50(v)/X51(v) board has two Xilinx CoolRunner-II CPLDs (handhelds.org
port wiki); software sees one 16-register block that switches power
rails, resets and enables for the board's peripherals, and reports a few
status bits.

## Address and access

| Item | Value | Confidence | Evidence |
|---|---|---|---|
| Physical base | `0x10000000` (PXA chip select 4) | confirmed | C; D (Windows Mobile maps it at `0xBB800000`); P |
| Size | 16 registers × 16 bits, offsets `0x00`-`0x1E` (2-byte stride) | confirmed | C; D (16-bit accesses at even offsets) |
| **Writes don't read back** | Reading an offset does not return what was written. `0x18` read `0x0000` while Windows Mobile had its backlight bit on; `0x16` read `0x0000` with the SD card powered. Some offsets read status inputs instead (`0x04`) | confirmed | P (2026-10-12: reads before RetroPane's first write: `00=0048 04=00a0 06=0002 14=0002`, the rest `0000`) |
| **Shared shadow convention** | Because writes don't read back, every Windows Mobile driver changes bits through one shared shadow copy per register (kept in shared memory, updated atomically) and writes the whole new value. A driver that writes a register without knowing the other drivers' bits switches their devices off | confirmed | D (the same set/clear helper in 17 drivers); P (see "Lesson" below) |

**Lesson (P, 2026-10-12):** RetroPane's CPLD driver kept its own shadow
starting at zero. Holding the CF card's reset (`0x18` bit 1) wrote `0x0002`
to `0x18`, clearing the backlight enable (bit 2) that Windows Mobile had
set: the panel went dark but kept its picture. Fixed then by setting the
backlight enable before the first write; fixed as a class on 2026-10-15
by seeding the shadow from Windows Mobile's own table ("Shadow at
hand-over" below).

## Shadow at hand-over (item 77, 2026-10-15)

| Fact | Confidence | Evidence |
|---|---|---|
| Windows Mobile's shared shadow is ten 32-bit slots in RAM at physical `0xA8001320`-`0xA8001347` (its drivers use the uncached view `0xAC001320`). Slot *i* holds register `0x02, 0x10, 0x12, 0x14, 0x16, 0x18, 0x1A, 0x1C, 0x1E, 0x08` for *i* = 0-9; offsets `0x00`, `0x04`-`0x06`, `0x0A`-`0x0E` have none | confirmed (code) | D (`Backlight`, `ddi`: the helper's 10-way switch and its address pool; the kernel's reboot uses the last slot for `0x08`) |
| Each change is an interlocked compare-and-exchange of the whole slot, then a 16-bit store of its low half to the register. The upper half of a slot is never set | likely | D (the helpers OR or clear the caller's 16-bit bits) |
| The LCD-type readout's enable (`0x1E` bit 3) and the reboot bit (`0x08` bit 1) are set only for a moment: Dell sets the enable, waits ~1 ms (a 1 ms sleep), reads, clears it at once; the panel type is read once and cached | confirmed (code) | D (`Backlight`); AxDroid (C) waits 1 ms before and after |
| The table's values on the X51v at hand-over (after a soft reset into Windows Mobile, then the card's loader): `02=00FD 10=1000 12=000F 14=0008 16=0003 18=0004 1A=0006 1C=000C 1E=0000 08=0000`; it passed every check and was adopted, backlight (`0x18` bit 2), SD and CF power kept. The next program resumed RetroPane's table (`RPCS`, check valid) with the same values. The LCD-type readout reads `0` at 0, 1 and 2 ms (Sharp 3.7" VGA) | confirmed | P, 2026-10-16, `rp-handover` runs 1-2 (`local/rp-handover-run1.txt`, `-run2.txt`) |

**RetroPane (2026-10-15, `rp_drv_cpld::handover`):** every program takes
the CPLD with the table (`devices::take_cpld` hands out the register window
and the 40 bytes at `0xA8001320`, reserved in memory-map.md; `Cpld::adopt`):

1. **RetroPane's table** (word 0 = `"RPCS"`, words 1-8 the sixteen registers,
   word 9 an FNV-1a check of words 0-8): resumed as is. The loader adopts
   first; every image it starts finds its table, and every change is
   written through, so one program's CF reset can't undo another's SD
   power.
2. **Windows Mobile's table**, adopted when it passes every check: no slot
   above 16 bits, the backlight enable on (HaRET runs with the screen lit),
   neither momentary bit set. Nothing Windows Mobile left on is switched off
   by accident: the whole class behind the blackout, not just its bit.
3. **Neither** (the emulator's empty RAM, a damaged table): RetroPane's own
   known-good defaults, `DEFAULTS`: backlight enable and SD power on (the
   two bits RetroPane needs that are confirmed on the device), all else off
   until a driver that owns it sets it. In this case nothing is written:
   registers no driver writes keep what is latched.

**The flash-installed OS (the end state):** no Windows Mobile runs, so
there is no table to adopt and nothing is latched but the CPLD's power-on
state. One CPLD driver (one owner, in the kernel's driver host) keeps its
shadow in its own memory (`Own`), writes `DEFAULTS` to every register at
start-up so the shadow is true from the first instruction, and the drivers
that own the rest add their bits in their own power-up sequences (the
display's guessed sequence bits in `0x12`, `0x14` bit 3, `0x18` bit 3 come
from item 72's own display set-up, measured, not copied). Same code paths
as today's: only the seed differs. Before that build, the remaining guessed
bits need their device experiments (open questions below).

**LCD-type wait:** one wait before the read (Dell's ~1 ms; AxDroid's second
wait after it is dropped: nothing reads after it). The shortest working wait
can't be measured on the X51v: its Sharp panel reads `0`, the same as an
enable that hasn't taken effect yet. Copied, tagged open: measure on a
Samsung panel (ID 2), if one turns up.

## Register bits

"Users" are the Windows Mobile drivers that switch the bit (D); the
function column is what the bit does where known, or a name-based guess
from its users.

| Offset | Bit | Function | Users (D) | Confidence | Evidence |
|---|---|---|---|---|---|
| `0x02` | `0x0040` | Wi-Fi power sequence step 1 (AxDroid writes it at `0x00`): **the mask of Wi-Fi's own pending flag**, `0x00` bit 6, which `pcc_socket` acknowledges as it arms GPIO107 (2026-12-25) | `pcc_socket`, `tiacxwln` | likely | D; C (offset `0x00`) |
| `0x04` (read) | `0x0030` | **which panel power sequence to use** (2026-12-25, `0x02110BB0`): the X51v reads bit 5 set and bit 4 clear (`0x00A0`), one of Dell's two sequences for VGA panels; the other needs both set. Panel supplies: `0x12` below | `ddi_2700g` | likely (code) | D; P (the reading) |
| `0x04` (read) | `0x0100` | **the battery latch, set = open** (2026-12-25, `keybddr.dll` `0x022095A4`): Dell suspends at once on it ([keypad.md](keypad.md)) | `keybddr` | likely (code) | D |
| `0x04` (read) | `0x0200` | **the serial cradle's connect line** (2026-12-25; [serial.md](serial.md)) | `serial32` | likely (code) | D |
| `0x04` (read) | `0x0002` | **CompactFlash card present when clear** | `pcc_socket` | likely | D; P (`0x00a0`, bit clear, with the card in) |
| `0x08` | `0x0002` | set by the kernel's reboot just before its board reset (GPIO99); purpose unknown | `nk.exe` (OAL) | likely | D (README.md "Software reset") |
| `0x10` | `0x0004` | **Bluetooth radio power, stage 2** (set after stage 1 and the 32 kHz clock; bluetooth.md) | `serial32`, `BTuartDMA` | likely | D (static, 2026-10-18) |
| `0x10` | `0x0008` | Wi-Fi power sequence step 5 | `pcc_socket`, `tiacxwln` | likely | D; C |
| `0x10` | `0x1000` | **CompactFlash slot power, stage 2** | `pcc_socket` | confirmed | D; P (the slot powers up and stays up) |
| `0x10` | `0x2000` | Wi-Fi power sequence step 4 | `pcc_socket`, `tiacxwln` | likely | D; C |
| `0x10` | `0x0100`-`0x0800` | **the notification light's pattern** (R741, the OAL's LED call, KernelIoControl `0x0101011B` tag `sDeL`, `nk` `0x8c254524`): written together, then `0x8000` set to show it; code 1/8/9 = `0x0400`, code 7 (battery low) = `0x0500`, any other = none ([battery.md](battery.md)) | OAL, `battdrvr` (via the call) | likely (code) | D |
| `0x10` | `0x8000` | **the notification light's latch**: cleared, the pattern bits written, then set when a pattern shows (the OAL's LED call); OemNotify clears it | OAL, `OemNotify` | likely (code) | D |
| `0x12` | `0x0001`-`0x0008` | **LCD panel supplies, sequenced**: `ddi_2700g`'s power-down (`0x1B24568`, REA 2026-10-28) clears bit 2, 1, 0 then 3, 1-30 ms apart, with GPIO 17 / 53 and the panel's serial line on GPIO 114-116 | `ddi`, `ddi_2700g` | likely (code); **the whole sequence, both ways, below: "The panel's power"** | D |
| `0x14` | `0x0002` | **Speaker amplifier** (on only for the speaker; 70 ms to settle) | `wavedev` | **confirmed** | D; P (Windows Mobile measured, `rp-wmaudio`; `rp-tone` run 9 played on the speaker, 2026-10-18) |
| `0x14` | `0x0004` | **the serial port to the dock connector** (2026-12-25): set while a serial cradle or a snap-on keyboard is attached, cleared otherwise ([serial.md](serial.md)) | `peripheral`, `serial32` | likely (code) | D |
| `0x14` | `0x0008` | display (AxDroid: audio amplifier, set at boot). **Clearing this or `0x1A` bit 1 for 1 s wedged the device** (no check-ins after it; hardware watchdog into Dell's factory prompt; rp-unplug run 1, 2026-10-16, docs/hw/udc.md T4): never cleared outside a run built to find out which | `ddi`, `ddi_2700g` | guess | D; C; P (the hang) |
| `0x16` | `0x0001` | **SD card power** | `pxa27x_sdhc` | confirmed | D; C; P |
| `0x16` | `0x0002` | **CompactFlash slot power, stage 1** | `pcc_socket` | confirmed | D; P |
| `0x16` | `0x0004` | Wi-Fi power sequence step 3 | `pcc_socket`, `tiacxwln` | likely | D; C |
| `0x16` | `0x0008` | **Bluetooth radio power, stage 1** (5 ms before the 32 kHz clock; bluetooth.md) | `serial32`, `BTuartDMA` | likely | D (static, 2026-10-18) |
| `0x18` | `0x0001` | **Bluetooth radio reset, active low** (set = running, cleared first at power-down; bluetooth.md) | `serial32`, `BTuartDMA` | likely | D (static, 2026-10-18) |
| `0x18` | `0x0002` | **CompactFlash RESET** (set = card held in reset) | `pcc_socket` | likely | D (held 100 ms after power-up); P (attach works through it) |
| `0x18` | `0x0004` | **Backlight enable** | `Backlight`, `ddi`, `ddi_2700g` | confirmed | D; P (clearing it darkened the panel, setting it lit it again, 2026-10-12) |
| `0x18` | `0x0008` | **the external (monitor) output's switch or power** (R668, 2026-12-11): `ddi_2700g` sets it only when its `LCD_CONFIG` word asks for the external head's flag (bit 3), then waits 100 ms, and clears it when that flag goes off (`0x2121bb4` through `0x210f404`, the shadow helper's slot 5 = `0x18`; the same helper's `(5, 4)` is the confirmed backlight bit). Its only writer in the driver. Off under Windows Mobile with no dock (`LCD_CONFIG` bit 3 clear, measured) | `ddi_2700g` | likely | D (REA, 2026-12-11) |
| `0x1A` | `0x0002` | **the backup battery's charger, most likely** (R741, read from `battdrvr`'s machine code 2026-12-12: slot 6, mask 2, set by the routine that fills Windows' backup battery fields, with a 2.5 h timer, cleared when it ends; the main pack charges in hardware; [battery.md](battery.md)). See `0x14`'s warning: never cleared outside a run built for it | `battdrvr` | likely (code) | D |
| `0x1A` | `0x0008` | **the notification light's power** (R741, the OAL's LED call `nk` `0x8c2536dc`: set for codes 1, 7, 8, 9, cleared otherwise) | OAL, `OemNotify` | likely (code) | D |
| `0x1C` | `0x0001` | Wi-Fi power sequence step 2 | `pcc_socket`, `tiacxwln` | likely | D; C |
| `0x1C` | `0x0002` | **Audio codec (WM8750) power** | `wavedev` | **confirmed** | D; P (set by Windows Mobile while audio plays; RetroPane's sound with it set, 2026-10-18) |
| `0x1C` | `0x0008` | **USB / dock** (AxDroid: "USB power?"): Windows Mobile's shadow read `0x1C` = `000F` docked and `0007` out of the dock, the same session (`rp-wmtones` runs 2 and 3, 2026-10-18); Dell's X51v driver sets it with a cable in and clears it without one (udc.md, 2026-12-25) | `usbfndrv` | confirmed (code; one observation) | D; C; P |
| `0x1E` | `0x0001`-`0x0004` | **the TSC2046 AUX input's analog switch** (REA #35, 2026-10-30): `battdrvr` sets these three bits (shadow slot 8, `0x023e2d18`, read from the machine code: the decompiler dropped the masks), waits 100 ms, then reads AUX (`0xE4`/`0xE5`). Its five settings, by what Dell does with each: `0,1,0` (bits 1, 2, 4 = 0, 1, 0) **the battery thermistor**; `0,0,0` the battery voltage (x 1.5); `1,0,0` the battery current; `1,1,0` the battery-type resistor (three types and "none"); `0,1,1` read, use not found. **Measured on the X51v (wifistart-104/106, 2026-12-09):** AUX as Dell reads it (`0xE4`) at settings 0/1/2/3/6: on battery 3581 (3.93 V x 1.5), 1047-1225 (the current: 730-854 mA, 1.05 mV for each mA; read as 342-359 until 2026-12-25 by the wrong scale, battery.md "The current's scale"), 755, 497, 755; on the dock's power (its power cable in) 3791, **0** (the current line reads only what the battery gives; the dock's USB cable alone leaves it reading, wifistart-106), 721, 505, 721. Setting 6 reads as setting 2 | `battdrvr` | confirmed (switching and the voltage, current and resistor readings); setting 6's signal unknown | D; P |
| `0x1E` | `0x0008` | write 1 to enable the LCD-type readout | `AximSDK`, `Backlight`, `battdrvr`, `ddi` | likely | C; D |
| `0x1E` (read) | `0x0003` | **LCD type**: 0 = 3.7" Sharp, 1 = 3.5" Sharp, 2 = 3.7" Samsung, 3 = 3.5" Sharp. Even = VGA (X50v/X51v), odd = QVGA | `AximSDK` | confirmed | C; A; P (reads 3.7" Sharp VGA on the X51v) |

## HTC's "EGPIO" CPLD: the likely design (2026-10-24, a lead, not yet checked on the X51v)

PhoneDB lists HTC as the X51v's designer and maker (source W), and HTC code
is already known in Dell's drivers (clocks.md). HTC's PXA27x boards use a
Xilinx CPLD as a GPIO and interrupt expander that Linux drives as
`htc-egpio` (`drivers/mfd/htc-egpio.c`, Linux 4.4; the HTC Magician's board,
`arch/arm/mach-pxa/magician.c` and `mach/magician.h`). What that design
does, against what we found here:

| HTC EGPIO (Linux, the Magician) | The X51v's CPLD (ours) |
|---|---|
| A Xilinx CPLD on a static chip select, a 0x20-byte window | CS4, a 0x20-byte window (the X50's: an XC2C128 CoolRunner-II, Xilinx) |
| Output registers don't read back: the driver keeps a cached copy and writes whole registers | **The same** (writes don't read back; Windows Mobile's shared shadow) |
| Input registers read the board's status lines | `0x00`, `0x04`, `0x06`, `0x14` read status (`0x04` bit 1: CF card) |
| **The CPLD's interrupt goes to PXA GPIO13, rising edge**; one register reads the pending lines and is acknowledged by writing `0xFFFF` to it (or 0, `invert_acks`); the line stays up until then | **GPIO13 rising is the CPLD's interrupt in Dell's kernel** (interrupts.md: CPLD bits 1, 8, 9 via GPIO13; bit 1 = CF socket status). And GPIO13 is **sticky** here: a card pull set it, a push back in didn't clear it, only Windows Mobile did (cf.md 2026-10-16) |
| The board ID read at offset `0x14` | `0x14` reads `0x0002` before any write (it also holds the speaker amplifier bit as an output) |
| After suspend the driver rewrites the cached outputs (the CPLD may have lost power) | Not yet looked at (RetroPane's suspend) |

**What it suggests (results, not decisions):** GPIO13 isn't a card-detect
line but the CPLD's "something changed" interrupt, latched until software
acknowledges it, which explains its stickiness and why the CPLD's `0x04` bit
1 worked as the detect (the loader's fix). If so, the loader and the OS
could take card, dock and button changes as interrupts from the CPLD instead
of polling. Unknown: which register is the acknowledge and what value (the
candidates are the offsets with no shadow slot: `0x00`, `0x04`-`0x06`,
`0x0A`-`0x0E`), and whether `0x14` is a board ID (the X50v would read a
different one). Reminder R24 holds the checks.

**Checked on the X51v (2026-10-24, `rp-storfast` C8, `local/rp-storfast-C7C8.txt`; the
user pulled the CF card and pushed it back, twice; reads only, every millisecond):**

| When | GPIO13 | `0x00` | `0x04` |
|---|---|---|---|
| Start (card in) | 0 | `0x00c8` | `0x00a0` |
| Pull begins | 0 | `0x00c8` | `0x00a4` (bit 2 set) |
| 14 ms later | **1** | **`0x00ca`** (bit 1 set) | `0x00a6` (bit 1 set: no card) |
| Push: card seated | 1 | `0x00ca` | `0x00a4` (bit 1 clear: card) |
| 640 ms later | 1 | `0x00ca` | `0x00a0` (bit 2 clear) |
| Second pull and push | 1 | `0x00ca` | the same two-step pattern |

What it shows (results; the acknowledge still to find): `0x04` bits 1 and 2 are two card-detect
contacts that make and break at different moments (the CF connector's CD1 and CD2, a likely
reading); `0x00` bit 1 is a **latched** "card changed" flag and **GPIO13 follows it and stays
high** after the card is back: HTC's EGPIO latched interrupt, and the October "sticky GPIO13"
explained. `0x06` and `0x14` never changed. `0x00` read `0x00c8` here against `0x0048` at the
October hand-over (bit 7: another latched flag?). Next (R24 step 1): which write Dell's kernel
makes to clear the latch.

**Dell's acknowledge, read from the kernel (R24 step 1, 2026-12-02; `nk.asm`, a hardware fact,
not yet written on the X51v):** the OAL's interrupt handler, on GPIO13's edge (`GEDR0` bit 13
cleared first, `0x8c246fd8`), calls the CPLD's handler (`0x8c246964`). It reads `0x00` (16 bits,
at `0xBB800000`), removes the bits a software mask holds off, and takes **one** pending bit in
this order, **acknowledging it by writing that bit alone back to `0x00`** (write 1 to clear):

| `0x00` bit | Dell's handling |
|---|---|
| 8 (`0x100`) | acknowledged; the keypad/power interrupt (interrupts.md 16) |
| 9 (`0x200`) | acknowledged; then `0x04` bit 9 read: set, interrupt 37; clear, a flag for interrupt 19 |
| 1 (`0x002`) | acknowledged; the CF socket's change (interrupt 21) |
| 3 (`0x008`) | acknowledged; passed on with a call (`0x8c25257c`, argument 8) |
| 6, 7 (`0x040`, `0x080`) | acknowledged and dropped (no interrupt): the two flags the October and C8 reads found standing (`0x00c8`, `0x0048`) |

So `0x00` is both the pending register and its acknowledge (HTC's EGPIO acknowledges the whole
register with `0xFFFF`; Dell clears one bit per interrupt). **Ours (rule 0):** read `0x00` once,
handle every pending bit, and write the handled bits back in one store, so no bit waits behind
the edge-triggered line (with GPIO13 held high by a second pending bit, the next rising edge
never comes: a bit Dell left set would be stranded until another source fired). Step 3 (R24)
proves it on the X51v: a CF pull, then `0x0002` written to `0x00`, GPIO13 watched to drop.

**The interrupt mask is `0x02`, 1 = off (read from Dell's kernel, 2026-12-25; D, code):**
- At a cold start (`0x8c247f54`) the kernel writes `0x02` = `0x3FF` (all ten off) and `0x00` =
  `0x3FF` (all acknowledged). Its shadow is the shared table's first slot (`0xAC001320`), the
  software mask the handler above removes from what it reads.
- Before suspend (`0x8c2520f0`) it writes `0x00` = `0x3FF`, then `0x02` = `0x2FD`: only bit 1
  (CF card) and bit 8 (keypad/power) stay able to raise GPIO13.
- So `0x02` bit 6 (`0x0040`), "Wi-Fi power sequence step 1" in the table above, is **pending
  flag 6's mask**, not a power switch (likely: the same register, the same bit order).
- The other outputs' cold-start values, all from the same function: `0x12`, `0x14`, `0x16`,
  `0x18`, `0x1C`, `0x1E` = 0 and `0x1A` = 6. A resume that finds the CPLD without power would
  start from these, then the shadow (ADR-0031 D3).

## The panel's power (D: `ddi_2700g`, read 2026-12-25; high for the order, nothing run)

The X51v's a08 driver and the l16 one differ in one unrelated line, so
either's addresses serve (l16's here). **Dell's own type number is not the
raw panel ID:** raw 0 (3.7" Sharp, the X51v) is the 2, raw 2 (3.7" Samsung)
the 3, raw 1 the 1, raw 3 the 0 (`0x1B24AD0`). For the Sharp panel:

| Step | Off (`0x1B24568`) | On (`0x1B24898`) |
|---|---|---|
| 1 | serial word (6, 5) | only if `0x12` bit 3 is clear in the shadow |
| 2 | GPIO17 low, output, plain (the light's PWM pin) | `0x12` bit 3 set; GPIO53 high |
| 3 | `0x12` bit 2 off, 20 ms | serial words (6, 7), (6, 5) |
| 4 | **`0x14` bit 3 off**, 10 ms | PWM1 set again (VCOM, backlight.md), 16 ms |
| 5 | `0x12` bit 0 off, 10 ms | `0x12` bit 2 on, 5 ms |
| 6 | `0x12` bit 1 off, 10 ms | `0x12` bit 0, **`0x14` bit 3**, `0x12` bit 1 on |
| 7 | serial word (6, 6), 20 ms | serial word (6, 1) |
| 8 | GPIO53, 116, 114, 115 low, 10 ms | the light's level and driver (`0x18` bit 2) |
| 9 | `0x12` bit 3 off | |

The serial word is eight bits, high first: three of address, five of data;
GPIO115 its select (low during the word), GPIO114 the clock (taken rising),
GPIO116 the data. About 90 ms off and 25 ms on. He sets the shadow's bit and
writes the register each time; the light goes off before the panel does.

**What the serial word talks to (2026-12-28; likely, by the match, nothing
run):** the panel has no timing controller of its own (LCP-04006A), so the
word goes to one on the board. Its layout and register 6 are those of the
timing controller in Sharp's Zaurus, as Linux's `corgi_lcd.c` drives it (facts
only): three bits of address, five of data, high first. There:

| Register | In the Zaurus | Dell's X51v driver |
|---|---|---|
| 0 | resolution: 0 VGA, 1 QVGA | never written. On the X51v (filmed 2026-12-30): bit 0 set is the whole size, bit 1 clear the 8 colors, bits 2 and 3 clear turn the picture over: `0D` is 8 colors, whole ([film](../reports/runs/2026-12-30-register0.md), [run](../reports/runs/2026-12-30-eight-colors.md)) |
| 1, 2 | clock phase; the light's duty | never written |
| 3, 4 | the panel's supplies | never written (the CPLD has them here) |
| 5 | general outputs, unused there too | never written |
| 6 | 1 start state, 2 start off, 4 power down, 8 VCOM off, 16 DAC off | 7, 5, 1 on the way up, 5 and 6 on the way down: the same meaning fits each |
| 7 | the syncs' polarity | never written |

`ddi_2700g` holds one routine for the word and five calls of it, all to
register 6. **The panel's 8-color mode (its pin `CO` low) has no register known
there.** Register 5's outputs could reach `CO`, or it
may be tied on the board: not known. (Two of Sharp's own documents read for it on
2026-12-28, its LSI catalog of 2002 and the LS037V7DD06's data sheet: neither
names the timing chip or gives the mode a current.) The test is two words,
register 5 all low and all high (ADR-0031, "8 colors"). **Run on the X51v
2026-12-28 (proven): neither does anything to be seen or measured.** Twelve
turns of ten seconds, filmed: the ramps smooth and a box of two grays one step
apart alike under both; 656 mA under all low (11 readings), 652 under all high
(12). Not to be tried again. Registers can't be read back. 3 and 4 are
never to be tried.

**What holds the panel in all its colors (2026-12-30).** The data sheet's
`CO` is high for 262,144 colors and low for 8, so on the X51v something holds it high: a strap, or an
output that is left on. Every output of the processor and of this chip was gone through:

| Output | At hand-over | Its owner |
|---|---|---|
| **GPIO106** | a plain output, **high**, in all 32 kept readings that show its level (Windows Mobile, 2026-10 on) | **none found**: no display, light, keypad, touch, battery, sound or card driver of Dell's (A08) names it, by a search of their machine code that does find GPIO53 and 114 to 116 in both display drivers; so the boot loader sets it |
| The 27 other plain outputs with no known job (19, 34, 35, 37, 39 to 41, 58 to 77) | all low | unused, by their number and level |
| This chip's `0x1A` bit 2 | set | the kernel's own, by the battery's charging state, before and after a sleep (`0x8c25368c`, four callers): **never to be tried** |
| This chip's `0x1C` bit 2 | set | the kernel's own, as it goes to sleep and as it sets up a clock (`0x8c253858`, `0x8c255668`): **never to be tried** |

**GPIO106 is not it, and is never to be driven low (run on the X51v 2026-12-30,
[report](../reports/runs/2026-12-30-pin106.md)).** The picture showed for a moment, the screen went
dark as the first turn put the pin low, and the log stops there; a reset brought the X51v back. So the
pin holds up something the whole device or its screen needs (likely a supply or a reset line; which is
not known). No output of the processor or this chip is left as a candidate. The 2700G's
GPIO0 is held low by Dell's driver while the panel shows every color (2700g.md), so it isn't `CO` either
(by reasoning, not driven); `CO` is likely tied on the
board, which only a look at the board would settle.

**An opened X51, not the v (somebody else's photos, a teardown posted at
<https://www.reddit.com/r/OldHandhelds/comments/1fpeek9/dell_axim_x51_teardown/>, seen 2026-12-30 at
1,080 pixels wide; no such board is at hand).** Read off the parts:

| Seen | Says | Confidence |
|---|---|---|
| The panel's label, Sharp LQ035Q7DH05 | the 3.5" 240 x 320 one: an X51 without the 2700G | confirmed |
| A large empty square of solder pads, another empty one beside it, an empty flat-pack's pads below | the 2700G's place, likely a memory chip's, and a flat-pack of about 48 pins with a metal pad under it (the VGA output's converter would fit: guess): so one bare board likely serves both models | likely |
| The panel's connector: contacts about 0.3 mm apart, some 60 of them; the print on its latch is likely the maker's part number (Hirose FH23-61S), not a pin's | LCP-04006A names FH23-61S-0.3SHAW(05), 61 pins, for the X51v's panel; which end is pin 1 isn't known | likely the same |
| TSC2046 (touch), WM8750 (sound), a TI Wi-Fi chip | the parts our drivers are written for | confirmed, on the X51 |
| A square chip with what looks like Xilinx's mark, a small 8-pin memory beside it | one of the two CPLDs of this page | likely |
| A Toshiba custom chip, TC200G04XBG, fitted here without a 2700G too | not known; the screen's timing chip would fit, since the panel needs one on both models and no other part here is without a job | guess |

**What it is good for:** `CO` is pin 57 of 61, `MO` 58 (LCP-04006A). In the post's photos at 2,000
pixels, nineteen looked at and the connector in three of them under two lights, its trace can't be followed:
it leaves under the connector's own body. **Closed for photos.**

**What the panel's own data sheet adds (read whole again, 2026-12-30):** `CO` is an ordinary 3.3 V logic
input that takes 1 uA at most, high or low, and no pull inside is named. So the board itself must hold it,
and a plain strap to 3.3 V would be enough (likely, about four in five by judgment; not seen). The sheet
gives no way to pick the mode but this pin, no command, and no current for it. With such a board at hand, no 2700G on it and the battery out, a meter could
follow it: to ground, to a supply, or to an empty pad. Pins 59 and 61 are
ground and 57 and 58 are not, which shows the right end was counted from. **Limits:** this panel's own
pin list hasn't been read, and a resistor fitted for one model may be missing on the other.

**So `0x14` bit 3 is one of the panel's supplies** (likely): it goes off and
on in the middle of the three others, every time Windows Mobile turns its
screen off. That makes `0x1A` bit 1 (the backup cell's charger) the likelier
of the two that wedged the X51v on 2026-10-16. **Not proven, so nothing of
ours clears `0x14` bit 3:** the run that finds out does Dell's whole sequence
off and on, attended (R659).

**Ours, written 2026-12-27, not run on the X51v** (`rp_hal_x51v::panel`): the
table's order both ways, the light's pin left to the PWM's own driver, VCOM
never stopped. Windows Mobile's table on the owner's X51v holds `0x12` =
`0x000F` and `0x14` = `0x0008` with the screen on (`rp-wm-states`, 2026-12-26),
and GPIO53 and 115 high, 114 and 116 low: what the order starts from.

**Where the interrupt would pay (R24, Claude's call, 2026-12-25):** the CF slot is polled only by
the loader (50 ms, one CPLD read, on the dock's power). The OS never polls it, and takes the power
button and the keypad by their own interrupts, so GPIO13 in place of the poll saves no battery
today. The loader's proven poll stays; the first OS part that watches the slot takes GPIO13 from
the start (`Cpld::pending`, `acknowledge`), with `0x02` as its mask.

## Sequences

**LCD type detection:** set `0x1E` bit 3 → wait ~1 ms → read `0x1E & 3` →
wait ~1 ms → clear bit 3.

**CompactFlash slot power and reset** (D; works on the device, P): see
[`cf.md`](cf.md) "Slot power and reset".

**Wi-Fi (ACX100) power-up** (C, confirmed in the same order by D, which
uses offset `0x02` where AxDroid writes `0x00`): Wi-Fi reset GPIO89 high →
~1 ms → `0x02 |= 0x0040` → ~1 ms → `0x1C |= 0x0001` → ~5 ms (D; AxDroid
waits 50 ms) → `0x16 |= 0x0004` → ~1 ms → `0x10 |= 0x2000` → ~1 ms →
`0x10 |= 0x0008` → ~100 ms → **GPIO89 low: the reset released**
(AxDroid's board file; GPIO89 is active high, the X51v 2026-12-09 read 0
with Wi-Fi on and the chip answered). The ACX100 then responds at
`0x2C000000` (PC Card socket 0 common memory), interrupting on GPIO107.
AxDroid's power-down ends with GPIO89 high again; Dell's (below) leaves it.

**Wi-Fi power-down** (D): `0x02 |= 0x0040` → clear `0x10` bit 3 → clear
`0x10` bit 13 → clear `0x16` bit 2 → ~5 ms → clear `0x1C` bit 0, ~1 ms
between steps.

## Open questions

- ~~What Windows Mobile leaves on at hand-over, register by register~~:
  measured (`rp-handover` 2026-10-16, "Shadow at hand-over"; HaRET leaves
  the table intact); the emulator's CPLD latches and `emu-cf` /
  `emu-handover`'s table use those values (rp-v0.18.0).
- The LCD-type readout's shortest wait (needs a panel whose ID isn't 0).
- The guessed rows (Bluetooth, audio, display, battery, notification):
  each needs a device experiment before a driver relies on it.
- `0x08` bit 1: set by the kernel's reboot before its board reset; what it does.
