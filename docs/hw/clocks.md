<!-- Static read of Windows Mobile's OAL (2026-10-15), hardware facts only (docs/CLEANROOM.md). Every value is a finding to work (docs/research/imitation-audit.md), not a decision: see ADR-0031. -->

# Clocks and core voltage under Windows Mobile (hardware facts)

Sources: `local/re/oal/nk.asm` / `nk.exe` (WM6.1 A08 OAL, VA base 0x8c200000). The table was also checked byte-for-byte in `rom-a08`, `rom-l11` and `rom-l16` .nb0: it is identical in all three.
Scratch disassembly was local to the session that did the read (not kept).
Clean-room: register values, addresses and ordering only. No code structure is reproduced.

## Address mappings seen (OAL virtual to physical)
| VA | Phys | Block | Confidence |
|---|---|---|---|
| 0xA8xxxxxx / 0xA9xxxxxx | 0x40xxxxxx / 0x41xxxxxx (+0x68000000) | peripherals (PM 0xA8F00000, GPIO 0xA8E00000, OST 0xA8A00000, ICU 0xA8D00000, clocks 0xA9300000) | high |
| 0xAA100000 | 0x48000000 | memory controller (MDCNFG +0, MDREFR +4, MSC0 +8, MCMEM0..MCIO1 +0x28..+0x3C) | high (the DRI mask 0xFFF and KxDB2 bit tests match MDREFR) |
| 0xAA000000 | 0x44000000 | LCD controller (LCCR0 +0, LCCR3 +0xC, LCCR4 +0x10) | medium-high (the bit usage matches LCCR3/LCCR4) |
| 0x8A536000 | internal SRAM (assumed) | The clock-change code and table are copied here at init (8c253194) | medium |

Note: MDREFR is phys **0x48000004**, not 0x4800000C (0x4800000C is MSC1). The OAL uses 0xAA100004.

## 1. Operating-point table (7 entries, 0x38 bytes each). RAM VA 0x8c506a78, nk.exe file offset 0x62278
Fields used: +0x00 CCCR, +0x04 CLKCFG (written OR 0x2 = F), +0x08 core voltage in mV (the voltage routine's key), +0x0C LCCR3, +0x10 LCCR4, +0x14 MDCNFG, +0x18 MDREFR, +0x1C MSC0, +0x20 MCMEM0, +0x24 MCMEM1, +0x28 MCATT0, +0x2C MCATT1, +0x30 MCIO0, +0x34 MCIO1.

| idx | CCCR | L / 2N / A | CLKCFG written | core MHz (turbo) | run MHz | mV field | LCCR4 | MDREFR | DRI |
|---|---|---|---|---|---|---|---|---|---|
| 0 | 0x00000107 | 7 / 2 / 0 | 0x2 (F) | 91 | 91 | 0x41A = 1050 | 0x80000000 | 0x201EE015 | 21 |
| 1 | 0x00000108 | 8 / 2 / 0 | 0x2 (F) | 104 | 104 | 0x41A = 1050 | 0x80000000 | 0x0014E018 | 24 |
| 2 | 0x02000110 | 16 / 2 / 1 | 0xB (T,F,B) | 208 | 208 | 0x48B = 1163 | 0 | 0x201EE030 | 48 |
| 3 | 0x02000190 | 16 / 3 / 1 | 0xB | 312 | 208 | 0x4F2 = 1266 | 0 | 0x201EE030 | 48 |
| 4 | 0x02000210 | 16 / 4 / 1 | 0xB | 416 | 208 | 0x5BE = 1470 | 0 | 0x201EE030 | 48 |
| 5 | 0x02000290 | 16 / 5 / 1 | 0xB | 520 | 208 | 0x5BE = 1470 | 0 | 0x201EE030 | 48 |
| 6 | 0x02000310 | 16 / 6 / 1 | 0xB | 624 | 208 | 0x626 = 1574 | 0 | 0x201EE030 | 48 |

The other fields are the same in every entry: LCCR3 0x04F00001. MDCNFG 0x0ACB2BCC.
- Indices 0-1: MSC0 0x12821898. MCMEM0 0x00010684, MCMEM1 0x000C0684, MCATT0/1 0x00010684, MCIO0/1 0x00010288.
- Indices 2-6: MSC0 0x128238D8. MCMEM0/1 0x00020508, MCATT0/1 0x00020E08, MCIO0/1 0x00020510.
- DRI × 32 / memory clock ≈ 7.4 µs at every point, so the refresh interval is held constant.
- HT (CLKCFG bit 2) is never set. B=1 and A=1 are used together for every point at 208 MHz and above.

| Fact | Value | Where | Conf. |
|---|---|---|---|
| MHz list the OAL reports for indices 0..6 | 91, 104, 208, 312, 416, 520, 624 (0x5B,0x68,0xD0,0x138,0x1A0,0x208,0x270) | 8c24aaa8-8c24aafc | high |
| CCCR writes | only one: `str` to 0xA9300000 at 8c258d54, immediately followed by CLKCFG = entry+4 OR 0x2 at 8c258d60. The code runs from its SRAM copy (0x8A536200) with IRQs off (8c20e288). | 8c258bb8-8c258e0c, copy at 8c253194 | high |
| Other CLKCFG writes | 8c25252c: CLKCFG=1 (T only). 8c252538: CLKCFG=0. No callers found. 8c258998 is a generic CLKCFG writer (copied to SRAM). | | high |
| 13 MHz mode (CPDIS/PPDIS, CCCR bits 31/26) | never used. No table value or CCCR write sets them. | | high |
| OSCC at startup | phys 0x41300008 = 2 (OON) | 8c2011b4 | high |
| Boot default index | from the board-ID register (VA 0xBB80001E bits 1:0, via 8c253724): type 1 → idx 5 (520), types 2/3 → idx 6 (624), else idx 4 (416) | 8c253b20 | medium |
| Highest index by model byte (0xAC00142F) | 0→3, 1→4, 2/3→5 (used by the "balanced" sub-command); the max index is stored at 0x8c53de74 | 8c24ab24, 8c24aca4 | medium |

## 2. Core voltage: GPIO VID pins, not I2C
| Fact | Value | Where | Conf. |
|---|---|---|---|
| Control method | three GPIO outputs: **GPIO3, GPIO4, GPIO38**, set and cleared through GPSR0/GPSR1/GPCR0/GPCR1 (0xA8E00018/1C/24/28) | function 8c253238 | high |
| mV to pin levels (GPIO38, GPIO4, GPIO3) | 1050 → 0,0,0. 1163 → 1,0,0. 1266 → 1,0,1. 1364 → 1,1,0. **1470 → 1,1,0** (same as 1364). 1467 → 1,1,1. 1574 → 1,1,1. Any other value: no change. | 8c253238-8c253340 | high (raw); the real rail voltage per code is unverified |
| PWR_I2C / PI2C (0x40F00180..1A0) | **not referenced** anywhere in nk.asm. PCFR is written with PI2C_EN (bit 6) clear (0x5031 and 0x81). GPIO3/4 are the PWR_SCL/PWR_SDA pins, used here as plain GPIOs. | grep, 8c24636c, 8c249874 | high |
| PVCR / PCMD0-31 / PWRMODE VC (0x8) | not referenced. PWRMODE values written are only 1, 3 and 7. | | high |
| Regular I2C (0x40301680) for the PMIC | no literal reference to 0xA8301680-0xA83016A0 in the OAL | | medium |
| PMIC part / slave address | **not found**: no I2C traffic and no part-number strings | | n/a |
| Order on a speed-up | if new mV > current: set the VID pins, wait 2000 units (8c253cc8 waits units×4 OSCR ticks at 3.25 MHz, so about 2.46 ms), then change frequency | 8c2533c8-8c2533f8 | high |
| Order on a slow-down | change frequency first, then lower the VID pins. No settle wait. | 8c253508-8c25355c | high |
| Equal mV | the VID pins are not touched | 8c2533d8 | high |
| Extra 60-unit wait (~74 µs) | before the change when the LCD-sync path was taken (r6) | 8c2533ec | medium |
| LCD around the change | LCCR3 = (old & 0xC0000000) or entry+0xC (0x04700001 if the panel/model query returns 3). LCCR4 = entry+0x10. Written after the frequency change on a speed-up and before it on a slow-down. A deferred path disables the LCD (LCCR0 & 0x07FFFFBF, ICMR bit 17), saves the index at 0xAC001447 and finishes in the LCD interrupt. | 8c253400-8c253500, 8c247258-8c2472b0 | medium |
| Before suspend | switches to index 0 (91 MHz), waits 20 × 4000 OSCR ticks (~24.6 ms), then restores the saved index byte | 8c2494a0-8c2494b8 | high |

## 3. Idle and sleep
| Fact | Value | Where | Conf. |
|---|---|---|---|
| Idle | PWRMODE=1 (8c24664c), called from OEMIdle at 8c249360. Sleep length is clamped to 30000 ms (0x7530); OSMR0 = OSCR + ms × 3250 (0xCB2 ticks/ms, so OSCR = 3.25 MHz); OIER bit 0 is set. The clock is not lowered on idle. | 8c24927c-8c249368 | high |
| Sleep | PWRMODE=3 in a loop (8c246424). Before it: PSPR = checksum; MDREFR &= 0xFFFFF000 (DRI=0); 32 KB D-cache clean (0x8A600000, 0x400 lines); PCFR=0x5031; PSLR=0xCC400004; PSSR=1; ICMR=0; 0x80000000 written to 0xA8000000-0xA800003C (DMA DCSR0-15); 0xD2 written to 0xBB900000 (board/debug port) | 8c246314-8c246424 | high |
| Deep sleep (PWRMODE=7) at 8c246894 | before it: PWER \|= 1; PRER \|= 0x7801; PFER \|= 0x5803; PEDR = 0x7803; then the same MDREFR, cache, PCFR=0x5031, PSLR=0xCC400004 and PSSR=1 sequence | 8c246720-8c246894 | high |
| "Power off" deep sleep (magic 'sOpF' = 0x46704F73 at 0xAC0013C4) | PFER bit 0 cleared; PCFR = 0x81; PSLR = 0xCC400004; PFER bit 1, PRER bit 1 and PWER bit 1 cleared; PWRMODE=7 | 8c249838-8c2498b0 | high |
| PCFR 0x5031 decode | bits 0 (OPDE), 4 (GPR_EN), 5, 12 (GPROD?), 14 (PO?). PI2C_EN and DC_EN are clear. **Names checked 2026-12-25** against Linux's `pxa2xx-regs.h`: OPDE 0, FP 1, FS 2, DS 3, GPR_EN 4, PI2CEN 6, DC_EN 7, FVC 10, L1_EN 11, GPROD 12, PO 14, RO 15; it names no bit 5. | | high, bit 5 unknown |
| PSLR 0xCC400004 | raw value. Upper byte 0xCC (SYS_DEL/PWR_DEL fields), bit 22, bit 2 (SL_PI). Check the names against the manual. | | raw high, names medium |
| Normal-suspend wake set-up (PWER/PRER/PFER/PKWR) | computed at runtime from saved variables (8c25216c-8c252184; PKWR from 0xAC001058 with bit 10 conditionally cleared at 8c2495b0). **Read 2026-12-25 (`0x8c2520f0`, `0x8c249464`):** PWER `0x80007803` (GPIO 0, 1, 11-14 and the RTC), PRER `0x6803` (rising: 0, 1, 11, 13, 14), PFER `0x5803` (falling: 0, 1, 11, 12, 14); first the CPLD's `0x00` written `0x3FF` (every pending flag cleared) and its `0x02` written `0x2FD`. PKWR's keys come from two settings (`0x2C300` and `0x40000`). With no usable battery only GPIO0, 11, 14 (PWER `0x4801`, the RTC too in one case) | 8c2520f0, 8c249464, 8c24a33c | high (code) |
| Debug/POST port | phys 0x14000000 receives 0xA1-0xA6 (exceptions), 0xAA-0xAC (boot) and 0xC3 (deep sleep) | 8c201020ff, 8c24688c | high |

**Coming back from sleep (D: the kernel's start `0x8c2010cc`, its sleep entry
`0x8c246150` and its resume `0x8c24643c`, read 2026-12-25; likely).** The
kernel does its own resume; Dell's bootloader only has to bring the memory
back and start the kernel's image again:

1. Before sleeping, the kernel writes a record of 54 words at the bottom of
   the RAM (physical `0xA8000000`): where to go on, the CPU's control word,
   page table and domains, every mode's registers, the GPIO alternates,
   directions and edges, the OS timers. Its checksum goes to `PSPR` (the low
   two bits kept as they were).
2. At **every** start the kernel's image begins the same way (`0xA8200000`
   jumps to `0xA8201000`): `RCSR` is read, then cleared. Bit 2 (woke from
   sleep) and a matching checksum: load the four CPU words from the record
   and jump to its first word. No match: an ordinary cold start.
3. The resume puts the registers back and clears the flags of what woke it.

The checksum is weak: only bit 0 of each word counts, so it tells a lost
memory from a kept one, not a damaged record from a good one.

**For ours:** a sleeping RetroPane needs its own few instructions at physical
`0xA8200000` and `0xA8201000`, its own record with a real checksum, and the
kernel's image kept clear of both. **To confirm on the X51v before relying on
it:** that the bootloader, after sleep, jumps there without loading the
system from the flash over it. The first try is a sleep with the clock's
alarm set, attended: if it fails, it ends in a cold start of Windows Mobile,
nothing lost but the unsaved.

**The pins just before Dell's sleep (D: `0x8c2496a0`, read 2026-12-25;
high).** After its record is made and before the RAM's refresh is handed over:

| Register | Value for a sleep |
|---|---|
| `PGSR1` (`0x40F00024`) | bit 11 (GPIO43) set only when a setting asks; bit 4 (GPIO36) set on one board type, else cleared |
| `PGSR3` (`0x40F0002C`) | bits 21 and 22 set (GPIO117 and 118, the I2C bus, held high) |
| `GPDR0` to `GPDR3` | `0xFBFB861C`, `0xFCEFBFFF`, `0x1207FFFF`, `0x007FE7C0` |
| `GAFR0L` to `GAFR3U` | `0`, `0x510`, `0x8`, `0`, `0xA0000000`, `0x500002`, `0x53C`, `0`: every pin plain but the memory bus's |

The other sleep levels are set elsewhere (not found in the kernel's sleep
path; most likely by the bootloader). The kernel first drops to its 91 MHz
point, voltage with it, and waits about 25 ms.

**Ours (2026-12-25, PC tests only, R740; on the branch `claude/battery-sleep`,
docs/design/sleep.md): `rp_hal_pxa27x::sleep`.** No memory
is set aside: a jump of 8 bytes is swapped into `0xA8200000` and `0xA8201000`
just before the sleep and out again at the wake; the record's check covers
every bit; the voltage pins (GPIO3, 4, 38), the clock and SDRAM's refresh stay
as the bootloader leaves them (before the sleep, since 2026-12-26, 91 MHz:
"The clock over a sleep" below). The image `rp-power` with `RP_POWER_SLEEP` is
the first run: its log lists every register as the bootloader left it, which
is what the OS's own resume will be built from.

**Windows Mobile's power states (D: the ROM's registry and `pm.dll`, read
2026-12-25).** The power manager holds a table of system states, each with
the level (0 = on to 4 = off) every device goes to:

| State | Devices | Backlight | Screen | Also |
|---|---|---|---|---|
| Backlight off | 0 | 4 | on | |
| Screen off | 0 | 4 | 4 | |
| User idle | 2 | 4 | 4 | |
| Unattended | 0 | 4 | 4 | sound at 4 unless a program holds it |
| Resuming | 2 | 4 | 4 | the 15 s after a wake nobody asked for |
| Suspend | 3 | | | network cards 4 |
| Reboot, cold reboot | 4 | | | |

A program can hold one device at a level (`SetPowerRequirement`), and a state
can't take the device below it. **The time to suspend: 2 minutes on battery**,
never on the dock, 15 s in "resuming" on either; the screen after 60 s
(`ScreenPowerOff`, a name in `gwes.exe` and `shell32.exe`). Corrected 2026-12-27: this said 3 minutes, from
`boot.rgu`; the registry the system runs on (`default.hv`) has
`BattSuspendTimeout` 120, and `BattUserIdle` and `ACUserIdle` 0 (that state is
never entered by itself). An owner's own Settings can differ.

**What `pm.dll` does itself (REA, 2026-12-27):** a table and a queue. A thread
waits on activity events and their time-outs (100 ms after the last touch or
key the user counts as inactive), then calls every device in turn with its
level. It touches no clock, voltage or register, and measures nothing.

**"Screen" at 4 is far more than the light off** (`ddi_2700g.dll`, REA):

| Step | What | Where |
|---|---|---|
| The panel's sequence down, its supplies off | board `0x12` bits 2, 1, 0, 3 in turn, with the waits between, and `0x14` bit 3 on the way up (cpld.md has both orders) | `0x02110568` |
| The light's enable off | board `0x18` bit 2 | `0x02110a80` |
| `ODFBPWR` = 3 | the frame buffer's own power | `0x021211f0` |
| `LMPWR` = 3, `SDCLK` = 0 | the memory's deepest rest | `0x0211fd74` |
| `SYSCFG` low byte only on the way back | the units' clocks | `0x021215d8` |

**Who asks for it** (`gwes.exe`, REA): its message thread, woken every 5 s,
adds up the time without input and compares it with `ScreenPowerOff`
(`0x45250`). A program's display escape 6147 with level 4 becomes the power
manager's state "screen off", level 1 its "on" (`0x70098`), which is what
`rp-wmstates`' screen-off step uses.

Every surface is marked lost and those that must live are copied to main memory
first (`0x021134e4`, `0x02114774`), so **the memory forgets at `LMPWR` 3**
(inferred). Levels 1 and 2 only drop the 2700G's interrupts.

**So the 47 mA of `rp-wmstates` is not Windows Mobile's lowest:** it held the
light alone at 4, the panel and the 2700G still up. Its "screen off" was never
measured; the program has that state now (built, not run). And left alone on the
battery Windows Mobile is asleep after 2 minutes, where RetroPane keeps its
clock lit at about 235 mA: for a device lying on the table, our own sleep counts
for more than any mA saved awake.

**Ours against it (rule 0).** Dell's states are a fixed table by time alone. The
shell knows what is on: the panel and the 2700G can go off the moment nothing
is to be seen, with a song still playing, and the clock can show by the light it
needs. Both need the screen-off level in our own driver: open.

**Standby (`PWRMODE` 2), from Linux's working PXA27x code (facts only, read
2026-12-25: `mach-pxa/standby.S`, `pxa27x.c`, `pxa2xx-regs.h`; Intel's manual
could not be fetched that night).** Dell never uses it.

- Before: `PCFR` FVC (bit 10) off, "which hangs" otherwise; `PEDR`
  (`0x40F00018`) cleared; the wake sources in `PWER` (GPIO n at bit n, the
  RTC's alarm bit 31, USB bit 26), their edges in `PRER` and `PFER`; keypad
  pins in `PKWR` (`0x40F00050`).
- The entry is one CP14 write. `MDREFR` isn't touched, so the memory
  controller does the self-refresh itself (inferred).
- The core goes on at the next instruction (inferred: that code clears
  `PSSR` right after), then `PSSR` PH (bit 4) and STS (bit 3) are cleared.
- `PSSR`: SSS 0, BFS 1, VFS 2, STS 3, PH 4, RDH 5, OTGPH 6.

**The voltage in standby** (Intel's PXA270 datasheet 280002 and design guide
280001-002, read 2026-12-26):

| Fact | From |
|---|---|
| Core 1.045 V least, 1.1 typical, 1.21 most (recommended) | datasheet table 5-6 |
| Lowest draw wants the core and the SRAM at 1.1 V | design guide 5.6 |
| Wake to run mode: 0.43 ms at least, 11.4 ms at most | datasheet table 6-9 |
| Outputs hold "the standby, sleep, or deep-sleep state" until `PSSR` PH is cleared | datasheet table 4-2, note 3 |

- So never from 624 MHz's voltage (Dell's 1574 mV). Of the codes only `000`
  (1050) and `100` (1163) lie inside, by the labels: the rail is unmeasured.
- **`PGSR` in standby: not clear.** The same note names it for sleep alone, so
  ours takes it to count: the three voltage pins' `PGSR` bits must be their
  levels, or no standby (`standby::fit`).
- Not found: the Developer's Manual's own words on this. Its copies could not
  be opened that day.

Ours: `rp_hal_pxa27x::standby`, entered from 208 MHz and 1163 mV by
`rp_hal_x51v::lowstandby` (ADR-0031, the proposed amendment of 2026-12-27; who
sets the pins' levels in Dell's system: battery.md, "The pins' levels in
standby").

**Run once on the X51v (2026-12-28, `docs/reports/runs/2026-12-28-standby-1.md`):**

- `PSSR` read `08` after it: STS, a real standby. The core went on at the next
  instruction; memory, clocks, voltage pins and power registers were as before.
- `PGSR0` `01300004`, `PGSR1` `00CF0002` as found: the voltage's code asleep is
  `000`. Reading them did no harm.
- That one did not end by its alarm, but by the reset button (rtc.md).

**Four more the same day, all ended by the alarm on its second** (3, 5, 20, 20 s;
`docs/reports/runs/2026-12-28-standby-2.md`): `PEDR` `80000000`, `RCSR` 0.
**`OSCR` starts again from 0 in standby** (`0x170` at the first look), so the
watchdog's match and every deadline must be set again from the RTC. `PGSR2`
`0003C000`, `PGSR3` `006005C0`. A wake by the power button is not shown yet.

- The 2700G's picture stops with the processor, so the panel must be off first.

## 4. Policy
| Fact | Value | Where | Conf. |
|---|---|---|---|
| Software interface | KernelIoControl 0x0101010D. Input DWORD: low byte = sub-command, bits 31:16 = argument. | AximSDK.dll Get/SetProcessorPowerMode; OAL dispatch table 8c24aa5c | high |
| Sub-commands | 0 = get mode (1/2/4, +0x10 if automatic). 1 = target idx 2. 2 = per-model middle idx (3/4/5). 3 = target = max idx. 4 = automatic on (0xAC001418=1, the cold-boot default). 5 = automatic off. 7 = set idx (arg) now. 8 = MHz of current idx. 9 = target = arg. | 8c24aa7c table | medium |
| Load thresholds / sampling period | **Found 2026-12-12 (R741): in `battdrvr.dll`**, a governor thread (`0x23de5cc`), not the OAL. See [battery.md](battery.md) "Dell's CPU speed governor": every ~250 ms the idle share from `GetIdleTime`/`GetTickCount`; a step up at once below 20% idle (10% near the top), a step down after four samples above 70/65/55/30% idle; the speed set through this IOCTL's sub-command 7 | battdrvr `0x23de5cc`-`0x23de9f0`; tables `0x23e4154`-`0x23e4248` | high (code) |

## 5. MDREFR handling on a frequency change (SRAM routine 8c258bb8)
1. New DRI = min(current DRI, the entry's DRI). If K0DB4 (bit 29) is clear in the current value and set in the entry, the entry's value is used as the base.
2. If the current value has K1DB2 or K2DB2 (mask 0xA0000) set and the new value has neither: first write DRI=0xFFF, read it back, wait 8 OSCR ticks (~2.5 µs), then write (base & 0xE3DFE000) OR DRI.
3. If the A bit goes 0→1: MDCNFG, MDREFR (same KxDB2 sequence), MSC0 and MCMEM/MCATT/MCIO are written **before** CCCR/CLKCFG. Otherwise they are written **after**.
4. MDREFR values: 0x201EE030 for 208 MHz and above (K0DB4, APD, K2DB2, K2RUN, K1DB2, K1RUN, E1PIN, K0DB2, K0RUN). 0x0014E018 at 104 MHz (no K1DB2/K2DB2, no K1RUN). 0x201EE015 at 91 MHz.

## Not found / open
- PMIC part, I2C slave address and register bytes: none exist in the OAL. Voltage is set by 3 GPIO VID pins. The voltage each pin pattern produces is unmeasured; the mV labels are Dell's numbers.
- Oddities: 1470 mV (idx 4/5) gives the same pin pattern as 1364; 1467 gives the same pattern as 1574.
- ~~The automatic load-based policy constants.~~ Found in `battdrvr.dll` (R741, battery.md).
- ~~Normal-suspend wake-enable values.~~ Read 2026-12-25 (section 3).
- The VA for 0x8A536000 and the board-ID register 0xBB80001E were not resolved through OEMAddressTable.
- `drivers-a08/PowerStateManager.dll` is HTC "Raphael" code (qtv_mp4_decoder / headset / A2DP hooks) and `battdrvr.dll` is an HTC-style SSP battery driver. Neither touches clock or voltage hardware: neither imports VirtualCopy/MmMapIoSpace, and battdrvr only uses KernelIoControl and GetIdleTime. (2026-12-12: that KernelIoControl and GetIdleTime are the automatic CPU speed policy itself: battery.md.)

## 5. Measured on the X51v (`rp-clocks` run F, 2026-10-21)

`local/rp-clocks-runF1.txt`: found `CCCR` `0x02000310` (L 16, 2N 6),
`CCSR` `0x30000310`, `CLKCFG` `0xB`, the core counted 623,999 kHz.

- **Confirmed: a `CCCR` write alone changes nothing.** `CCCR` asking 2N 2
  (`0x02000110`): `CCSR` unchanged, the core counted 623,975 kHz.
- **Confirmed: the fault path's put-back keeps the running point** (C31)
  and, with C42's option b, leaves `CCCR` naming it (`0x02000310`).
- `CLKCFG` read `0xB` as Windows Mobile left it: bit 1 (F) reads back as
  last written. Written without F by a put-back, it reads `0x9`; the point
  (turbo, fast bus) is the same.

## What each reset does to the clock and the pins

Intel's PXA27x Developer's Manual (280000), read online 2026-12-25: 3.4.4 to
3.4.7, tables 3-2 and 3-31. Confirmed by the datasheet; not measured here.

| Reset | I/O pins | `CCCR`, `CKEN`, `CCSR` | Core after it |
|---|---|---|---|
| Power-on, the reset pin | reset state | reset | L 7, 2N 2: 91 MHz |
| Watchdog | reset state | reset | 91 MHz |
| GPIO1 | reset state | **kept** | as it was |

The watchdog also drops `PWR_EN` and `SYS_EN` and follows a power-on's timing
(3.4.5.1). For the core voltage's pins (GPIO3, 4, 38) a watchdog reset is
therefore the same start as putting the battery in.

**The clock over a sleep** (the same manual, 3.6.9.1 to 3.6.9.4, read
2026-12-26; not measured here): the PLL starts again with `CCCR`'s multipliers
and the turbo off, so a sleep from 624 MHz (L 16, 2N 6) would wake at 208 MHz,
on whatever voltage the pins give then. The pins hold their `PGSR` levels
asleep. Dell's kernel goes to its index 0 first (91 MHz, the lowest voltage)
and waits 25 ms. So do we (`rp_hal_pxa27x::sleep`):

| Register at the sleep | Dell's | Ours |
|---|---|---|
| `CCCR` | `0x107` | `0x107`, or no sleep |
| `CLKCFG` | T, HT, B off | the same |
| `MDREFR` interval and dividers | `0x201EE015` | the same, or no sleep |
| `MSC0`, `MCMEM`, `MCATT`, `MCIO` | the faster 91 MHz row | left as at 208 MHz: more wait states than 91 MHz needs |
| Voltage pins | `0,0,0` (1050) | not written: as they were, higher or the same |

**Ways back that don't depend on the sleep itself** (2026-12-26):

| Way | Holds? | From |
|---|---|---|
| A second RTC alarm | no: one line, one enable (`PWER` bit 31), so it fails with the first | the manual |
| The watchdog | no: the OS timer's 3.25 MHz clock is off asleep | the manual |
| The reset button | yes, with a hand: Windows Mobile. No restore prompt seen after it so far, not proven never | done on the X51v many times |
| GPIO99 (`reboot-wm`) | awake only: it takes running code | X51v, 2026-10-17 |
| Standby first (`PWRMODE` 2) | tries the same alarm line without the bootloader; needs the clock and the voltage down first (section 3); done on the X51v 2026-12-28: its alarm ended four, on their second | the manual, Linux |

**Dell's restore prompt** is in the bootloader, which no image we hold
contains, so what it tests is not known from code. What is seen so far, not proven: it comes
after a watchdog reset, and has not come after the reset button or GPIO99. The kernel
reads `RCSR`'s four reset bits and clears them (`0x8c20118c`), so that bit is
the likely test (inferred).
