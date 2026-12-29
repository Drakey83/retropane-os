# The start-up table: the board set up by us, for a start from flash

**Status: a plan, 2026-12-26. No code. The coordinator reads it first and picks the kit (not
21).** The rule it needs is a proposed amendment in
[ADR-0031](../adr/0031-clocks-and-power-states.md) (after D7, which already covers the clock).
Tracked under R740.

**Why.** `emu-today-switches` found a backlight the OS never lit when it found it dark. Looking for
the same fault elsewhere gave 16 places where the OS relies on what Windows Mobile left set. After
Windows Mobile none of them shows. After Dell's bootloader alone, some may.

**Confidence words.** *Recorded*: read on the X51v. The main source is the loader's start-up log,
taken before the loader's first register write: 9 X51v starts (`local/cardlog/loader-0001` to
`-0005`, `-0007`, `-0008`, `-0024`, `-0029`), so "9 of 9" below means all of them. The probe of
2026-10-11 is a tenth reading of most of them. *Dell's code*: a finding, never enough to write a
value by itself here.

## What a log can and can't tell us

- **After Windows Mobile, a comparison checks the table, not the bootloader.** Every value below
  was recorded after Windows Mobile, so a later start after Windows Mobile will match it whatever
  Dell's bootloader does. It can't say how far off a start from flash would be.
- **That comparison is already made.** The loader's log holds the pins, clocks and bus timings of
  each start. All 9 agree on every value the table would write but one: the brightness (duty
  `0x89` six times, `0x67` three times), which is the user's and not in the table.
- **What does tell us: the first sleep.** Waking goes through Dell's bootloader, and `rp-power`
  with `RP_POWER_SLEEP` (run 3 of [device-rule0-runs.md](device-rule0-runs.md), built, not run)
  logs 41 registers as the bootloader left them: the bus timings, every pin's function and
  direction, the edges, the peripheral clocks, the timers and the interrupt masks. `PSSR`, the core
  clock and the CPLD it logs beside them. Added 2026-12-26, reads only, once before the sleep and
  after each wake: `RTTR`, `KPKDI`, both PWMs (the backlight and VCOM), `SXCNFG`, `BOOTDEF`,
  `ARBCNTL` and `OSCC`. So this run also gives `RTTR` and `KPKDI` their first X51v recording. The
  2700G stays unread: without its power a read could stop the bus. One caution: the bootloader may do less on a wake than on a cold start.

## The rule: which start is it?

| Start | What the table does |
|---|---|
| After Windows Mobile, or unsure | **compares and logs, writes nothing.** One line for each difference, one line "all as recorded" otherwise |
| From flash, on an X51v (CPLD `0x06` reads `0x0002`) | compares, writes only what differs, reads it back, logs old and new |
| From flash, on any other model | compares and logs, writes nothing |

**Why not "write what differs" after Windows Mobile too** (the coordinator's first wording): it
would not leave things alone. In one of the 9 starts Bluetooth was on, and its four pins read
differently; and the loader itself changes pins, the brightness and the CPLD's timing before the OS
runs. A start is "from flash" only when our own flash entry says so; the default is "unsure".
The comparison must read before the loader's first write, where its start-up log already does.

## The table, in order

**Two passes.** All of it is compared first. Then the writes, in this order. A pin is written level
first, then direction, then function, as `rp-drv-pxa-gpio` does, so no pin drives a wrong level
in between.

| Step | Place (list of 16) | Value | Proven by | If it were wrong |
|---|---|---|---|---|
| 1 | **4: our saved CPLD table** | on a start from flash, ignored and cleared before anyone adopts it | our own code: the check word passes after a reset that keeps the RAM | none from clearing it. Left alone, a driver believes a part has power when it hasn't |
| 2 | **9: bus pins** | GPIO18 function 1 in; 33, 49, 78, 79, 80 function 2 out | recorded, 9 of 9 | an access to the 2700G or the CPLD may never end: the device hangs until reset |
| 3 | **9: bus timings** | `MSC1` `0x24842481` (2700G), `MSC2` `0x7FF47FFC` (CPLD; our faster value follows as today) | recorded, 9 of 9 and the probe | too fast: wrong reads and writes to the 2700G or the CPLD, so a wrong CPLD bit too. This is why it comes before both |
| 4 | **5: SD pins** | GPIO32 function 2 out; 92, 109, 110, 111, 112 function 1 out | recorded, 9 of 9 (a card in each time); the X50v's one recording has all six as plain outputs | no card, so no log and no files. Two sides driving one line if a data pin were a plain output |
| 5 | **6: touch pins** | GPIO23, 25 function 2 out; 26 function 1 in (24 and 94 are set by the driver today) | recorded, 9 of 9 | no touch, or every tap at the top left |
| 6 | **7: button pins** | GPIO90, 91, 100, 101 function 1 in; 97, 98 function 3 in; 103, 105 function 2 out | recorded, 9 of 9; which pin is which row is read from the PXA27x's pin names, to check | dead buttons |
| 7 | **10, 11: card and Wi-Fi bus pins** | GPIO48, 50, 51, 54, 55 function 2 out; 56, 57 function 1 in; 102, 104 function 1 out | recorded, 9 of 9 | no CF card or Wi-Fi; a card's answer missed, so an access that never ends |
| 8 | **11: their timings** | `MCMEM0`, `MCMEM1` `0x00020508`; `MCATT0`, `MCATT1` `0x00020E08`; `MCIO0`, `MCIO1` `0x00020510`; `MECR` `3` | recorded, 9 of 9 | too fast: wrong bytes on a card. A CF write is the one place this could cost the user data |
| 9 | **12, 14 and the sensing pins** | plain inputs: GPIO0, 11, 12, 13, 14, 27, 52, 83, 84, 85, 86, 87, 88, 93, 94, 107; plain outputs, low: GPIO81, 89 | recorded, 9 of 9 | an input made an output fights the part that drives it: every one of these stays an input |
| 10 | **3: backlight pin** | GPIO17 function 2 out | recorded, 9 of 9 | a dark screen, or full brightness |
| 11 | **16: the held inputs** | `PSSR` bit 5 cleared (by writing it as 1), nothing else | recorded: 0 in 9 of 9 after Windows Mobile; that a reset sets it is from Intel's manual, to check | nothing known: it only lets the inputs through. Left set, buttons, touch and card detect may read nothing |
| 12 | **1: the 2700G** | our own whole start-up (`rebuild::run`), its 146 values | our own code on the X51v, runs Z4 and Z5 of 2026-10-20 | a dark or torn picture until the next reset. **Not shown yet:** from a chip without power (both runs began with the panel and supplies on), and its later `GPIOLO` write (R613) |

After it: the OS as today, whose `adopt` finds the picture running, then the brightness.

**Two of the 16 had no value until the X51v was read on 2026-12-26 (rp-asfound, visit 1). Whether they join
the table is decided when it is built; what Dell's bootloader alone leaves is still unread:**

- **13, the day clock's trim (`RTTR`)**: `0x80007FFF`, the same as Dell's start code writes. Wrong, the clock runs
  fast or slow. Its top bit locks it until a reset (R1310, [rtc.md](../hw/rtc.md)).
- **7, the buttons' settling time (`KPKDI`)**: `0x142D`, the same as Dell's code. Too short, one
  press counts twice; too long, presses are missed.

**Place 8 (the core clock) is not in the table.** ADR-0031 D7 already decides it: the flash start
sets 624 MHz and its voltage code. It is on the list below because both are the to allow.

**Place 15 (the charge rate, GPIO36) is not in the table.** It stays as found, on purpose.

**Every other pin is compared and logged, never written.** A pin whose job isn't known may switch
something we haven't met. GPIO2, 20, 21 (the SDRAM's own), 3, 4, 38 (voltage), 36 (charge), 53
(panel) and 99 (reset) are never written by this table, and neither are `MDCNFG` and `MDREFR`: the
code runs from the memory they control. `MSC0`, the built-in flash's timing, is left too.

## For approval, not in the table

| # | What | Value | Proven by | If it were wrong |
|---|---|---|---|---|
| A | Core clock and voltage for a start from flash | 624 MHz, code `111` (ADR-0031 D7) | `CCCR` `0x02000310` recorded 9 of 9; the pins GPIO3, 4 and 38 all high, 9 of 9 | too little voltage: silent errors. Too much: heat |
| B | The panel's VCOM voltage: PWM1 and GPIO16 | `1` / `0x46` / `0xD7`; function 2 out | recorded, 9 of 9 and the probe. Dell's code can take another value for a unit from memory, so another X51v's may differ | flicker, and pictures burnt into the panel if held for hours |
| C | The panel's supplies, CPLD `0x12` bits 0-3, with GPIO53 and the panel's serial line (GPIO114-116) | Windows Mobile's table holds `0x000F`, 9 of 9 | the values recorded; the order and the waits only from Dell's code | supplies in the wrong order can harm a panel for good |
| D | The backlight's enable, CPLD `0x18` bit 2, and the SD slot's power, `0x16` bit 0 | on | both bits proven on the X51v | the bits are safe, the write isn't free: the chip can't be read back, so writing one bit writes all sixteen, and the others in `0x16` and `0x18` (Bluetooth, Wi-Fi, CF, the monitor output) would go off if the bootloader had them on |

**C may never be needed.** Dell's bootloader shows its own boot screen, so it most likely switches
the panel and the 2700G on itself. If the first sleep and the first flash start show that, C stays
unwritten and step 12 only runs when the picture isn't there.

## Proving it, cheapest first

1. **On the PC, from logs we already have:** the table as data, checked against the 9 recordings
   word for word, and refused if it names a pin or register on the never-list. No device run.
2. **In the emulator:** every pin, timing and the 2700G at the chip's own reset values, then the OS
   comes up, sees its card, a tap and a button. The same start with each step left out must fail,
   so the check is known to notice. The emulator needs those reset states first.
3. **In an ordinary kit:** the compare-and-log half only. Expected: "all as recorded". A difference is
   a wrong table or another unit, and is worth more here than on the day of a flash start.
4. **The first sleep**, with the extra reads: what Dell's bootloader leaves. This cuts the table to
   the lines that are really needed.
5. **The X51v, a start from the card that first puts one block back to its reset value**, one block a
   run, from step 5 (touch) on, the user's "ready" each time. Never the bus pins or timings (steps 2,
   3): those are proven by the sleep's log and the emulator only, because a wrong moment there hangs
   it.
6. **The flash itself:** not part of this plan.

## Rule 0

- **Dell and Windows Mobile:** each driver sets its own pins as it loads,
  so nothing holds the whole board's state and a missing piece shows only when that part is used.
- **Linux:** one pin table for each board, written at every start whatever is there.
- **Ours:** one table too, but made from this board's own recordings, compared before anything is
  written, and silent when all is right. It can be checked whole on the PC before a device ever runs
  it, each line names its proof, and a start after Windows Mobile can't be changed by it because that
  path has no write in it.
- **Cost:** 51 pins and 9 timing words are about 200 bytes as data; the compare is some 30
  register reads. Estimates, not measured. The table is read once at the start and nothing stays in
  RAM.

## Open

- What the bootloader leaves (step 4 above decides most of this page).
- Which image holds the table: the flash entry isn't designed. The table belongs in `hal/x51v`, so
  the loader and the OS can both use it.
