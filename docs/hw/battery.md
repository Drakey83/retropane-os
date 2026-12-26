# Battery and charger (X51v)

How the X51v's battery is read and charged. The source is Windows
Mobile's battery driver `battdrvr.dll` (a08 ROM), read from its machine
code and its Ghidra decompile (`local/re/ghidra-c/imgfs-a08_battdrvr.dll`,
`local/re/cf/battdrvr.dis`; Dell's files stay in local/, paraphrased
here). Confidence: **D** = Dell's code read (what the driver does, not
yet proven on our board), **P** = proven on the X51v by our own run.
Started 2026-12-12 (R741, the owner: "we need to do all of it then and
make it even better"; "I want to use understanding the way the battery
works to help us get the best battery life possible").

## Who does what

There is no smart gauge chip: the battery is a plain lithium-ion pack
with a thermistor and an ID resistor, and **the driver itself is the
gauge and the charger's supervisor**. It loops forever, roughly every
3 s (the RTC's seconds, `RCNR` at `0xA8900000`), and in each pass:

1. Reads five analog signals through the touch chip's AUX input, the
   CPLD `0x1E` switch set to each in turn, 100 ms settle each
   ([touch.md](touch.md), [cpld.md](cpld.md)) | D; P (the readings,
   wifistart-104/106)
2. Works out the battery type, temperature, voltage and current.
3. Reads the charger's state pins and the external power pin.
4. Computes the percentage (its own model, below) and smooths it.
5. Sets the main charge rate (GPIO36) and, every 30 s, the backup
   cell's charger (CPLD `0x1A` bit `0x0002`).
6. Raises the low, very low, critical and over-temperature notices.

## The pins and bits

| Signal | Where | Meaning | Conf. |
|---|---|---|---|
| External power | GPIO11 level (driver's GPIO table) | 0 = external power in (the dock's power cable) | D; P on the X50v (udc.md) |
| Charging | GPIO93 level (`GPLR2` `0xA8E00008` bit 29) | 0 = the charger is charging | D |
| Charger idle / on battery | GPIO88 level (`GPLR2` bit 24) | with external power in and GPIO93 high: 0 = charge done (the driver shows 100%) | D |
| Charge current select | GPIO36 output (`GPSR1` `0x40E0001C` / `GPCR1` `0x40E00028`, bit 4; `FUN_023e2fb8`, and the OAL's `0x8c2536b8`) | set only for battery type 3, and cleared above 45.0 °C; clear for the other types | D |
| **Backup battery charger (most likely)** | CPLD `0x1A` bit `0x0002` (shadow slot 6) | 1 = charging. Read from the machine code: `FUN_023e2f8c` passes slot 6, mask 2 to the board-bit set/clear helpers; its only caller is the routine that fills Windows' **backup** battery fields (`BackupBatteryVoltage`, `BackupBatteryLifePercent`, `BackupBatteryFlag`, offsets `0x30`, `0x0E`, `0x0D` of the power status at `0xAC006100`) | D (code) |

**Warning (cpld.md, 2026-10-16):** clearing CPLD `0x1A` bit `0x0002` (or `0x14` bit 3: that run cleared both, so which is unknown)
for 1 s once wedged the X51v into the hardware watchdog. Dell's driver
does clear it (the backup cell's charge timer ended, see below), so the bit is safe to
clear in some state Dell's driver knows and that run didn't (likely:
external power present versus not). Until a run proves which, our
code never clears it outside a run built to find out (the board-bit
rule).

## The five readings (TSC2046 AUX, `0xE4`/`0xE5`)

| CPLD `0x1E` bits 1,2,4 | Signal | Driver's use | Conf. |
|---|---|---|---|
| `0,1,0` | thermistor | temperature in tenths of a degree C (B = 3174 K, touch.md) | D |
| `0,0,0` | battery voltage | x 1.5 (a divider), in mV | D; P |
| `1,0,0` | battery current (discharge only; 0 on external power) | the IR-drop correction | D; P |
| `1,1,0` | battery ID resistor | the type, below | D; P (497 raw on battery, 505 on the dock, the owner's pack) |
| `0,1,1` | **a second thermometer** (a 100 kohm thermistor, B = 4360 K, under 127 kohm; which part it sits on: not known) | every 30 s, tenths of a degree at `0xAC001718`; the OAL has its own copy of the conversion (`0x8c24c480`). On the X51v it read the same as `0,1,0` (755 and 755, 721 and 721), so there the second sensor may not be fitted, or its switch not reached (open) | D; the equal readings P |

## Battery types (the ID resistor)

The ID reading, scaled `raw * 30000 / 4096`, picks one of three types
(anything else: "no battery"). Each type has its own internal
resistance and voltage-to-percent table:

| Type | ID window (scaled) | Resistance factor (milliohms) | Very low notice below | Critical below | Discharge table points (0.1 mV) |
|---|---|---|---|---|---|
| 0 | 3010-4540 | `0xEB` = 235 | 25% | 14% | 3.596 3.677 3.697 3.757 3.837 V |
| 1 | 4550-6270 | `0xFA` = 250 | 25% | 14% | 3.519 3.639 3.689 3.739 3.836 V |
| 3 | 6280-10950 | `0xA5` = 165 | 12% | 7% | 3.510 3.673 3.695 3.750 3.850 V |

Type 3 has the lowest resistance, its own low-battery levels (and its "low" flag below 10% where the others have 20%), and is
the only type that gets GPIO36 (the higher charge current, likely the
extended 2200 mAh pack; types 0 and 1 the standard 1100 mAh). **The
owner's pack is type 0** (2026-12-25, from wifistart-104 to -110's seven
surveys: raw 497-505, 3,640-3,699 scaled; an earlier note here gave the
thermistor's 755 as the ID): GPIO36 stays low for it, so the 45 °C cut has
nothing to lower on this unit.

**Corrected 2026-12-25: the rate's pin is GPIO36, not GPIO68** (this page
and the OS had 68 since 2026-12-12: the register taken for the third GPIO
bank's). Checked by the same block's voltage pins: the OAL sets GPIO38 with
bit 6 of the same `0x40E0001C`. It agrees with cf.md: Windows Mobile leaves
GPIO36 an output at 0 on this unit (type 0), and the Axim wiki saw it go to
1 with the charger. The heat guard never acted on 68 in a kit: until
ae6b0c51 no reading was trusted, and that commit's branch holds this fix
too (merge them together).

## The touch chip's reference (2026-12-25, P)

Every reading above is a conversion against a reference, and the X51v has
two: the board's 3.0 V (the chip's own switched off, command `0xE4`,
Dell's way) and the chip's, switched on by the command's low two bits
(`0xE7`; the chip's diodes need it). TI's sheet says the second is 2.5 V.
**On the X51v it is 2.697 V:** the same signals read both ways in the
seven surveys of 2026-12-09 differ by 1.1125, whatever the signal (717/798,
505/562, 1047/1165, 1135/1263). The 3.0 V is right to about 1%: a full
battery on the dock reads 4,153-4,193 mV by it in 672 readings (a lithium
charger stops at 4.2 V). Two things of ours were wrong by this:

- **The heat guard (R741) could never act.** It trusts the thermistor
  only when the chip's own thermometer agrees within 15 °C. By 2.5 V the
  chip read 25-31 °C under it (8-20 °C on a running X51v): **all 714
  readings in the card logs were refused.** One gain of 1.097 fits them
  all, the same from 8 to 19 °C. By 2.697 V the chip reads about 5 °C
  under the charging battery and every one is trusted. The thermistor in
  those logs: 35.8-48.8 °C, on the dock.
- **Our current was read by the wrong reference.** The current alone was
  read with the internal reference on and scaled by 3.0 V: 1.1125 times too
  high, on top of a wrong scale (next section).

Ours now: the current with the reference off, and the chip's reference
measured with every temperature reading (one signal converted both ways,
`rp_drv_battmeter::ref_mv`), so each device has its own and its drift is
followed.

## The current's scale (2026-12-25)

**The AUX line gives 1.05 mV for each mA**, so a current in mA is the
reading in mV / 1.05 | D (the machine code at `0x23dfe48`-`0x23dfea0`: raw
x 30000 >> 12, x 10, / 105 by a multiply, stored at `0xAC00611C`, the
`BatteryCurrent` a Windows Mobile program reads; ours gives Dell's figure
for all 4,096 readings, tested).

Ours had been `mV x 0.4019` since 2026-12-09. **That is Dell's scale for the
backup cell's voltage** (`0x23dec30`), taken for the current's because one
Wi-Fi reading came out near Windows Mobile's figure. With the reference
(above), **every mA figure of ours logged before 2026-12-25 is to be
multiplied by 2.13** (10 / 10.5 / 0.4019 / 1.1125); Windows Mobile's own
figures were right all along.

Three checks that don't use Dell's code:

| Check | Old scale | This scale | Against |
|---|---|---|---|
| The backlight, off to as found (80%) | 54-60 mA | 128 mA | 107 mA by Windows Mobile's gauge for its own; the panel's datasheet 486 mW |
| Busy against asleep at 624 MHz | 85 mA | 181 mA | the PXA270's datasheet, 925 mW against 260 mW: ~175 mA at 3.8 V |
| The resistance the drain logs teach | nothing learned in any run | 14 of 16 load changes in range | dock pulls and load changes agree: 380 and 570 milliohm |

**R659's table again** (ours x 2.13; Windows Mobile's as read):

| State (on battery, no Wi-Fi) | Ours | Windows Mobile |
|---|---|---|
| Idle, the light as found (80% ours) | 592 mA | 157-168 mA |
| Busy, the same light | 773 mA | 503 mA |
| Idle, the light off | 464-479 mA | 50 mA |
| ... turbo off while asleep | 466 mA | |
| ... the 104 MHz point | 437 mA | |
| ... and the 2700G's cores stopped | 428 mA | |
| Wi-Fi idle, screen on | 588-599 mA | 341-350 mA |
| Wi-Fi sending | 722-833 mA | 341-567 mA |

So **ours draws more in every state measured, busy too**, and the gap at
idle is ~430 mA (~1.6 W), not 170. The processor can't be all of it: at
624 MHz asleep it is ~70 mA by its datasheet. Some 250 mA is there busy or
idle: a part left on that Windows Mobile turns off. Finding it is the first
job of the battery line (R659). **First suspect: the Wi-Fi chip.** Ours
draws the same with Wi-Fi joined and idle (588-599) as with it "off" (592),
where Windows Mobile's costs it ~185 mA; so the radio may have been powered
in our "off" runs (likely, not proven: the CPLD's five Wi-Fi bits as each
image finds them settle it). **Likelier since
2026-12-25** (the radio session's reading of old runs, not proven): the
processor staying awake, not the chip: its sleep was worth ~90 mA with
Wi-Fi joined and the chip's power save ~15, both on the old scale (x 2.13
for true). `rp-power`'s watched run names the part.

**The owner's pack is worn:** from about 90% to 15% it gave ~140 mAh in
13 minutes (today-0094) and ~120 in 8 (today-0024), where a new standard
pack holds 1,100 mAh. Battery hours on this X51v say nothing about the OS
until the pack is replaced; milliamps do.

## The percentage (Dell's model)

- **IR correction:** the measured voltage plus current x the type's
  resistance (its factor is plain milliohms: 235 x mV / 1050 at 1.05 mV a
  mA), so a load doesn't read as a lower charge.
- **Temperature correction:** below 25.0 °C each table point is
  lowered by (25.0 °C - T) x the type's slope (a cold cell reads low).
- **Table:** the corrected voltage against the type's five points
  gives 0, a base, +2, +10, +20, and above the top point a straight line
  from 55% to 100% (`0x23e00a8`-`0x23e01c8`): 55 + 45 x (V - top) / (full -
  top), where full is 4,150 mV, plus the IR correction, less 0.2 mV for
  each mA and less a cold cell's correction (D, 2026-12-25). So Dell's gauge
  has five points and one line; ours keeps its twelve-point curve.
- **Smoothing:** on battery the shown level falls at most 1% per two
  passes and never rises; on the charger it rises at most 1% per six
  passes and shows 99% until the charger says done, then 100%.
- **Dead:** below 3,450 mV (corrected) the level is forced to 0 and the
  "battery empty" path runs.

## Temperature limits

| Flag | On | Off | Use | Conf. |
|---|---|---|---|---|
| over-temperature | 63.0 °C, two passes in a row | below 60.0 °C | **the device is forced to sleep**: at the end of that pass the driver waits 3 s (`Sleep(3000)`) then calls `SetSystemPowerState(NULL, POWER_STATE_SUSPEND, POWER_FORCE)` (`0x200000`, `0x1000`, read from the machine code at `0x23e1404`); `BatteryOverTempNotification` names it to the shell | D (code) |
| hot | 48.0 °C | below 48.0 °C | still to trace | D |
| charge-current cut | 45.0 °C | below 45.0 °C | GPIO36 cleared (slower charging when hot) | D |
| cold | below -1.0 °C | above -1.0 °C | still to trace (charging below 0 °C damages a lithium cell) | D |

**RetroPane's (R741, 2026-12-12, `shell/today/src/osbatt.rs`):** the
thermistor read on each minute's reading (a third mux step, settled as
the others), converted by Dell's own curve computed offline into a
65-point integer table (within 0.5 C of the float curve from -20 C to
90 C; Dell's driver ran floats and a logarithm every 3 s). Each reading
is checked against the touch chip's own two-current thermometer
(TI's method, no calibration): a thermistor reading more than 15 C from
it is logged and not acted on, so the divider (the one part of the
conversion still to prove on the X51v) can never slow the charger or
rest the device by mistake. The limits are Dell's: over 45 C the charge
rate's pin (GPIO36) is lowered if it was high and put back as found
under 44 C, only in a build with `RP_TODAY_CHARGE_CUT` (off by default
since 2026-12-25, the pin then never written: not yet run on the X51v;
the heat is judged and logged all the same) (RetroPane never raises it: Dell does for battery type 3
only, and the owner's pack's type is unconfirmed); over 63 C on two
readings in a row the device rests (the standby face, the light down,
"Battery hot: resting"; Dell forces a suspend, which RetroPane doesn't
have yet) until under 60 C. Every reading's two temperatures go to the
card log, the data to prove the divider. Still to build: "cold" (no
charge below 0 C: Dell's flag has no reader in its driver, so its use is
unknown), and the suspend itself (ADR-0031).

## The backup battery and its charge timer

The X51v has a small internal backup cell that keeps memory alive while
the main pack is out. `FUN_023dec30`, every 30 s, fills Windows' backup
battery fields from the voltage reading (scaled by 0.4019) and charges
the cell: when its level (10% steps between 1,215 and 1,315 of that
scale) is under 100%, it sets CPLD `0x1A` bit `0x0002` and starts a
**2.5 h timer** (9,000 s); the bit is cleared when the timer ends, when
the main battery is flagged dead (bit `0x40`, so a dying pack isn't
drained further into the backup), or when the scaled reading is 1,999
or more. Flags: high at 60% and up, low below 60%, critical below 21%.
The RTC going backwards is handled. **Still to prove** on the X51v
(R741): which voltage the scaled reading is (the main pack's reading is
the same AUX setting, so the backup cell likely shows there only with
the pack out), and that the bit is the backup cell's charger.

**The main charger** has no switch in this driver: the charge itself
runs in hardware whenever external power is in. The driver reads its
two state pins (GPIO93 charging, GPIO88 done), sets the charge rate
(GPIO36, battery type 3 only, cut above 45 °C), shows 99% until done,
and forces the device to sleep above 63 °C. Whether the hardware also
stops charging when hot or cold by itself is still to find (the
charger chip is unidentified).

## The low-battery light (the OAL's LED call)

Below 20% (type 3: 10%) the driver sets the notification light's
pattern through the OAL (`FUN_023dde24`: KernelIoControl `0x0101011B`,
input `{'sDeL', &request}`, the request's first word 7; 0 clears every
request, on the charger). The OAL keeps one 28-byte request per
requester (0-7, at `0x8c547500`) and the light shows the winner: the
number is the requester (1 the notification-LED driver, 7 the battery
being low; 2 is seen only combined), and 1 together with 2 shows as
code 8, 1 together with 7 as code 9 (the high byte of `0xAC001464`
holds the other requester while the notification LED's is on). The OAL's
handler (`nk` `0x8c2545fc`, a state machine kept at `0xAC001464`) and
its writer (`0x8c254524`) drive the light through the CPLD | D (code):

1. CPLD `0x1A` bit `0x0008` on for codes 1, 7, 8, 9 (the light's
   power), off for the rest (`0x8c2536dc`);
2. CPLD `0x10` bit `0x8000` cleared;
3. CPLD `0x10` bits `0x0100`, `0x0200`, `0x0400`, `0x0800` each set or
   cleared from a pattern row (`0x8c20c960` + row x 16): code 7 (battery
   low) row 4 = `0x0100` and `0x0400`; codes 1, 8, 9 row 3 = `0x0400`;
   others row 0 = none;
4. CPLD `0x10` bit `0x8000` set again when a pattern shows.

So the board's light has a small pattern engine in the CPLD (bits
8-11, latched by bit 15). Only two Dell modules ask for it (the tag
`sDeL` searched in every a08 file): this driver and `nleddrvr.dll`,
Windows CE's notification-LED driver (IOCTLs `0x1050400`/`0x1050404`:
one LED, its blink setting kept at `0xAC001478`, `0xAC001440` bit `0x80`
set while it works). So this is the **notification and charge light**;
no software in Windows Mobile drives the radio light (R738: its colours
come from the radio chips themselves, as the Wi-Fi chip's activity pin
and the Bluetooth chip, docs/hw/acx100.md and bluetooth.md). Which
colour and blink each pattern is: a watched run with photos.

## Dell's CPU speed governor (also in this driver)

`battdrvr.dll` also runs Windows Mobile's automatic CPU speed policy
(`0x23de5cc`; our clocks.md had it "not found": the OAL only switches
speed when asked). Read from the code and its tables (`0x23e4154`-
`0x23e4248`, the decompile's `0x01e6f154`-`0x01e6f248`) | D (code):

- **Sample:** every ~250 ms (`WaitForSingleObject` on its event for 200
  ms, then `Sleep(50)`), the share of the time idle since the last
  sample, from `GetIdleTime` and `GetTickCount`.
- **Steps:** the X51v's model byte (`0xAC00142F` = 2 or 3) gets six
  steps, OAL speed indexes 1-6 = 104, 208, 312, 416, 520, 624 MHz (the
  91 MHz index 0 is never chosen). Model 0 stops at 416, model 1 at 520.
- **Up:** at once when idle falls below 20% (10% at the 520 and 624
  steps).
- **Down:** after four samples in a row above 70% idle (208, 312), 65%
  (416), 55% (520), 30% (624); never below 104.
- **Floors:** with `0xAC001440`'s bits `0x861` set (bit `0x20`
  Bluetooth up, `0x40` Wi-Fi up, and two more still to name) the speed
  never drops below 208 MHz; bit `0x100` floors it at 104.
- **Manual modes** ("Power" control panel, AximSDK): sub-commands 1-5
  and 9 of KernelIoControl `0x0101010D` (clocks.md) set a target or turn
  the automatic mode off (`0xAC001418`); a pending request in
  `0xAC00141B` is applied on the next sample.
- **The switch:** KernelIoControl `0x0101010D` with `(index << 16) |
  0x407` (sub-command 7, set the index now), the OAL then changes the
  clock, the core voltage pins and the memory timing (clocks.md
  section 2 and 5).

- **On external power** (GPIO11, automatic mode) the floor is the top
  step: the X51v runs at 624 MHz the whole time it's on the dock's
  power. On battery the floor is 208 MHz with a radio on, else 104;
  while the notification-LED driver works (`0xAC001440` bit `0x80`)
  the floor is the top step too. In the manual modes the ceiling is
  208 MHz. The battery level never changes the ceiling.

**Ours against it** (ADR-0031's power states): Dell samples four times a
second whether anything runs or not, steps one level at a time (five
steps and over a second from 104 to 624 MHz under a sudden load), and
holds 208 MHz whenever a radio is on. Ours knows what is about to run
(a frame due, a game in Game Mode, audio's deadline) and sets the speed
before the work, not after a quarter second of lag; sleeps the
processor between events instead of sampling; and keeps each radio's
floor only while it moves data. The meter (R659) measures each
choice.

## Its calls into Windows CE

The driver's imports (named from the a08 ROM's `coredll.dll` exports by
ordinal; the decompile calls them through stubs at `0x01e6f000`): the
power manager's `SetSystemPowerState`, `GetSystemPowerState`,
`PowerPolicyNotify`; `KernelIoControl` (the board's IOCTLs); the
registry; `InterruptInitialize`, `SetInterruptEvent`, `CreateThread`,
`CeSetThreadPriority`, `WaitForSingleObject`, `Sleep`, `GetIdleTime`;
`CeSetPowerOnEvent`; the C runtime's software floating point (`__muld`,
`__divd`, `log`: the thermistor's B-equation, in doubles). The battery
notices are functions in Dell's `OemNotify.dll` (the board's notice and
LED driver), loaded by name with `LoadLibraryW`/`GetProcAddressW`
(names and slots read from the machine code at `0x23de234`-`0x23de2ec`):

| When (the driver's decision) | Calls |
|---|---|
| level below 14% (type 3: 7%) | `OemCaution_3` (the critical warning) |
| level below 25% (type 3: 12%), once until it rises | `OemCaution_1` (the low warning) |
| level 0 (below 3.45 V corrected): the pack is empty | `CreateBattery0Notify` |
| otherwise (and on the charger) | `RemoveBattery0Notify` |
| 63 °C, before the forced sleep | `BatteryOverTempNotification` |
| power source change | `OemNotifyPowerHandler` (with `PowerPolicyNotify`) |

Also in its strings: `Software\WLAN Utility` `CDisableWLANAutoPowerOff`
(a Wi-Fi setting it reads), `HTC_LeaveIdleMode`, the registry values
`PollInterval`, `PollPriority256`, `PddBufferSize`, and the
`SYSTEM/BatteryAPIsReady` event. Its interface to programs is Windows
CE's battery driver IOCTLs `0x290400`-`0x290414` (the power status
structures `GetSystemPowerStatusEx2` returns).

## What's still to read (R741)

Read since: the notices (OemNotify), the over-temperature sleep, the
CPU governor, the backup cell's charger. Still open:

- where the second thermometer (`0,1,1`) sits, and who reads its
  `0xAC001718` (the conversion and the gauge's top line were read
  2026-12-25);
- the "hot" (48 °C) and "cold" (-1 °C) flags: set, and no reader found
  in this driver (they reach Windows' power status, or nothing);
- what each light pattern looks like (a watched run with photos).
  Requester 2 is found (`0x8c257c60`, below);
- `PowerStateManager.dll` is
  not a power path: it is HTC's media helper, keeping Windows Mobile in
  "unattended" mode (screen off, music on) while a wired headset or a
  Bluetooth A2DP headset is connected (its strings; the floor for
  ours: music keeps playing with the screen off);
- every fact above proven on the X51v by a watched run: the charger's
  pins as the dock's power goes in and out, the backup cell's reading
  with the pack out, the governor's speeds against the meter.

## The kernel's own charging, while the device sleeps (D, code, 2026-12-25)

The driver is stopped in suspend, so the OAL wakes for the charger's pins and
does the charging itself (`0x8c257c60`, from the suspend's wake path):

- the light's requests: **2 = charging, 3 = charged**, 3 + n = the charger's
  fault n (`0xAC00615B`);
- the rate's pin (GPIO36): high below 45.0 C, low from 45.0 C, high again at
  41.9 C or less. A wider band than the driver's own, which has none;
- the driver's percentage is kept and set to 100 when the charger says done
  above 4,099 mV.

**For ours:** the guard's release at 44 C is narrower than this; no change
until the X51v shows the rate flapping. Charging in our own standby needs no
wake for the rate on a type 0 pack, whose pin stays low.

## How we beat it (rule 0, the owner 2026-12-12: best battery life)

Dell's design is a 3 s polling loop that wakes the processor and reads
five signals with 500 ms of settling every pass, plus a fixed
five-point table per type written for 2005's cells. Ours:

- **The gauge sleeps:** read on the minute already (osbatt.rs), each
  signal only when needed, the settle time measured rather than 100 ms,
  and the charger's pins as interrupts (GPIO93/88/11 edges) instead of
  polling, so the processor stays asleep.
- **Coulomb counting:** the current reading integrated over time gives
  real milliamp-hours used, with the voltage table only as the anchor
  at rest; the percentage and "time left" stop jumping with load.
- **Learned capacity:** each full charge and discharge measures the
  pack's real capacity (an old pack holds less), kept on the card, so
  the percentage and time left are true for this battery.
- **The curve fitted to this cell:** from our own logged drains (C119),
  not Dell's 2005 table or a textbook.
- **Battery life from the facts:** the power policy knows the
  milliamps of each part (R659's meter work) and the real charge left,
  so it can slow, gate or sleep parts by what each costs.
- **Safe charging kept:** the temperature limits, the backup cell's
  timer and the dead-battery rule are the floor (R740), and a gentler top-off is an
  option (stop at 80-90% when docked for long, the way modern phones
  protect the cell) for the owner to choose.
