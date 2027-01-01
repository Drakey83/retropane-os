# ADR-0031: RetroPane owns the CPU clocks, voltage and power states

- **Status:** Accepted (2026-10-15: the decision was V1-V4 as recommended)
- **Date:** 2026-10-15
- **Audit item:** 67 (docs/research/imitation-audit.md, "CPU clock, voltage,
  power states": the highest-value item)

## Context

Until now RetroPane never programmed `CCCR`, `CLKCFG` or `PWRMODE`. It ran
at whatever Windows Mobile left before HaRET started the loader: 520 MHz
turbo on one boot (`CCSR 0x30000290`, `CLKCFG 0xB`, probe 2026-10-11), 624
MHz on another (perf.md, 2026-10-11). Its only power state was
`PWRMODE = 1` (idle) in `rt::idle`. Every benchmark depends on the clock,
and so does the battery. The finished OS boots from flash with no Windows
Mobile underneath, so nobody else will set anything up. This ADR is
written for that end state, and the SD-card stage runs the same code
(memory: "bare metal first").

What the chip offers (PXA27x Developer's Manual, section 3):

- **Core PLL:** run = 13 MHz x L, turbo = run x 2N / 2 (2N 2-6, at most 624
  MHz). The system bus is run (`CLKCFG` B, fast bus, up to 208 MHz) or run
  / 2. The memory clock is the system bus (`CCCR` A) or run / 1, 2 or 4 by
  L. The SDRAM clock is the memory clock, or half of it (`MDREFR` KxDB2;
  104 MHz at most).
- **Turbo on/off** (`CLKCFG` T, or HT for half) switches the core between
  run and turbo **without relocking the PLL**. Any multiplier change needs
  F (a relock). During the relock the SDRAM self-refreshes, so the change
  must run from code already in the I-cache.
- **Power modes** (`PWRMODE`, CP14 c7): 1 idle (core clock stopped, wake on
  any interrupt), 2 standby (SDRAM self-refresh, PLLs off, wake on
  GPIO/RTC/OS-timer-4..11 at 32 kHz), 3 sleep (core off, SDRAM
  self-refresh, wake through the power manager), 7 deep sleep (32 kHz
  oscillator only). Deep idle = idle in 13 MHz mode (`CCCR` CPDIS/PPDIS:
  the peripheral PLL stops too).
- **CP14 performance monitor:** the cycle counter `CCNT` (CP14 c1, c1) and
  four event counters. A read costs a cycle or two, against 846 ns for an
  OS-timer read (perf.md).

What the board does (`docs/hw/clocks.md`, a static read
of WM's OAL; facts only):

- **The core voltage is set by three GPIOs** (GPIO3, GPIO4, GPIO38), not by
  a PMIC on the power I2C. GPIO3/4 are the power I2C pins, used as plain
  GPIOs. Codes per frequency (`rp_hal_x51v::vcore`): 104 MHz and below
  `000`, 208 MHz `100`, 312 MHz `101`, 416 and 520 MHz `110`, 624 MHz
  `111`. The probe's levels under WM at 520 MHz read `110`, which agrees.
- WM raises the voltage, waits ~2.46 ms, then changes the frequency. Going
  down, it changes the frequency first, then lowers the voltage.
- WM's seven points are 91, 104, 208, 312, 416, 520 and 624 MHz. From 208
  MHz up they all use L 16 with A and B (bus and memory at 208 MHz), and
  624 is L16 x 2N6. WM never uses HT or 13 MHz mode. Its idle is
  `PWRMODE = 1` with no clock change. Its boot point depends on a board-ID
  register (624, 520 or 416).

## Decision

### D1: operating points (`rp_hal_pxa27x::clocks::POINTS`)

Seven points: 104, 156, 208, 312, 416, 520 and 624 MHz. **Every one uses
the fast bus and the alternate memory clock**, so the bus, the SDRAM and the
2700G never run slower than the run frequency allows (208 MHz from the 208
point up). The top point is **L16 x 2N6**: run 208, turbo 624, bus and
memory 208 MHz. The alternative, L24 x 2N4, would drop the bus to 156 MHz.
At L16 x 2N6, turbo off gives 208 MHz with no relock. Every point is
checked against the chip's limits (`Point::legal`) before it is used.

Every change is first worked out as a pure `clocks::plan` (the register
writes in order), and `change` only executes it. A host test runs every
pair of points, both ways, turbo on and off, and checks that the final
refresh interval is always the rule's for the new memory clock, that the
interval is never late during the change, and that any memory-clock change
is a relock. A switch can't skip the `DRI` rewrite (memory-timing report:
a stale interval at a lower memory clock corrupts SDRAM silently).

The SDRAM refresh interval is **derived** from the 64 ms rule and the row
count in `MDCNFG` (49 at 208 MHz, against WM's 48), not copied. Around a
change:

- the shorter of the old and new intervals goes in before the change;
- the SDRAM divider is set before a speed-up and cleared after a
  slow-down. When clearing it, the longest interval goes in first and the
  final value follows 3 µs later. That is WM's stricter order; Linux writes
  the final value at once. Until we understand the difference, this is a
  finding to work.

### D2: policy: race to idle, with turbo on demand (vote V1)

The scheduler (ADR-0010, already tickless) knows two things: whether any
thread is runnable, and when the next timer is due. The policy uses those,
not load sampling.

1. **Work queued → 624 MHz.** The PLL stays at L16 x 2N6 and voltage code
   `111` while the device is in use (screen on). Runnable threads switch
   turbo on (one `CLKCFG` write, no relock). This is "turbo at 624 MHz when
   work is queued".
2. **Nothing runnable → idle** (`PWRMODE = 1`) at once. The core clock
   stops. Turbo goes off first, so an interrupt's first instructions run at
   208 MHz and turbo comes back only if a thread wakes. Whether that costs
   or saves anything is measured in step (b).
3. **A long idle ahead** (screen off, next deadline beyond a break-even
   time measured in step (c)) → relock to the **104 MHz** point and lower
   the voltage to `000`, then idle or standby (D3). On wake with work, the
   voltage goes up (settle), then the PLL relocks to 624 MHz.
4. **Background-only work** (screen off: music, sync) → the 208 MHz point
   at code `100`. Energy per cycle scales with V², so a lower voltage saves
   energy where a lower clock alone doesn't. This applies only when a
   deadline-driven task says it doesn't need speed (an audio decoder knows
   its period).

Why race to idle rather than load-sampling scaling (Linux "ondemand",
WM's automatic mode): at a fixed voltage, a slower clock does the same
work with the same energy for the switching and more for the leakage (it
stays awake longer), and it adds latency. The only real saving is voltage,
and that needs a relock and a ~2.5 ms settle on the way up, too slow to
chase load. So the voltage drops only for known-long idles and for declared
background work, and turbo, which is free to switch, covers the
interactive case.

### D3: idle depths and what wakes them

| Depth | Entered when | Wakes on | Exit cost |
|---|---|---|---|
| Idle (`PWRMODE` 1), current point | nothing runnable | any unmasked interrupt (tickless alarm on OS timer match 1, devices) | ~µs (measure, step c) |
| Low idle: 104 MHz, code `000`, then idle | screen off and next deadline > break-even | same | relock + ~2.5 ms voltage settle before 624 |
| Standby (`PWRMODE` 2) | screen off, no audio or DMA streaming, next deadline > standby break-even | GPIO edges (power button GPIO0, keys, card detect), RTC alarm, OS timer 4-11 on the 32 kHz clock | ms: PLLs relock (measure) |
| Sleep (`PWRMODE` 3) | user "off" (power button) | power button, RTC alarm (calendar), charger/cradle edges; WM's `PWER 0x80007803` (GPIO0, 1, 11-14, RTC) is the candidate list, a finding to work | resume through the boot path (RAM kept, self-refresh) |
| Deep sleep (`PWRMODE` 7) | battery critical | power button only | cold boot |

**A finding for the sleep design, not a ruling (2026-10-24, reminder R24,
docs/hw/cpld.md "HTC's EGPIO CPLD"):** the X51v's board CPLD looks like HTC's
"EGPIO" design (PhoneDB: HTC made the X51v), whose Linux driver rewrites every
CPLD output from its shadow after a resume because the CPLD may lose power in
suspend. If ours does, sleep must restore the shared shadow on wake (backlight,
card power, codec, Wi-Fi bits) before anything uses them; and the CPLD's latched
interrupt (GPIO13, the "card changed" flag `0x00` bit 1, proven 2026-10-24)
belongs in the wake sources above. Both to be checked on the device when sleep is
built.

Deep idle (13 MHz mode) is **not used** for now. It stops the peripheral
PLL, which stops SD, USB, UART and I2S. Standby saves more and wakes on
the same events, so deep idle has no niche unless step (c) shows standby's
wake cost is too high for audio-off screen-off waits.

**Standby built 2026-12-25, not run on the X51v (R136, R372):**
`rp_hal_pxa27x::standby` (what is known of it: docs/hw/clocks.md section 3).
One call always arms the real-time clock's alarm, at most an hour ahead, so
it can't sleep without a way back; only the alarm and, if asked, the power
button wake it; the power registers, the alarm and the interrupt masks are
put back. `rp-power` with `RP_POWER_STANDBY` runs it four times,
**attended**: Dell never uses standby, so nothing has shown this board
waking from it. Until then the OS sleeps in idle only.

**Amendment, 2026-12-26 (Claude's call; R136, R659): refused where the
voltage doesn't fit.** Intel gives the core 1.045 to 1.21 V in standby
(docs/hw/clocks.md section 3), so `standby::enter` refuses a core over 208
MHz, any voltage code but `000` and `100`, voltage pins whose `PGSR` bits
differ from their levels, and an alarm that doesn't read back as armed; the
sleep refuses the last too. Both test runs end at their first BAD.
**Proposed, not built, not asked of the user:** the way in (turbo off, then
code `100`, `PGSR` the same) and back (voltage, 2.46 ms, turbo). It moves the
voltage pins, so it needs the yes by name.

**The way into standby (amendment, proposed 2026-12-27; Claude's call, the
owner's delegation 2026-11-30, for writing it and testing it on the PC only;
R136, R659).** No run on the X51v and no kit is covered: both wait for the
coordinator's written word and the owner's own yes by name.

*A finding:* Dell never enters standby, and nothing in his system writes the
three voltage pins' levels asleep (docs/hw/battery.md, "The pins' levels in
standby"). Before his sleep he drops to `000`, which is what those levels are
after a reset, so his pins don't move either.

1. **From 208 MHz at `100` (1,163 mV),** the way down the OS already has
   (`rp_hal_x51v::lowvolt`), not from `000`: 1,050 mV lies 5 mV above Intel's
   least for standby and nobody has measured the rail.
2. **The pins' levels asleep first, at the full voltage:** the three pins
   checked as plain outputs, `PGSR0` and `PGSR1` read, their three bits alone
   changed to `100`'s, read back. A difference: put back, no standby.
3. **Then the voltage, then the standby.** Turbo is never on while the voltage
   is low. A line is on the card before each of the three.
4. **After the wake** `PSSR` PH is cleared first: the pins then go from the
   level held to the same level driven. `PGSR` as found after that, then the
   voltage, its settle, the clock. Pins that don't read the full voltage's
   code after three tries: the clock is held at 208 MHz, the screen says to press
   reset, and the program stays there with the watchdog fed. (Corrected
   2026-12-28, the coordinator's review: it was "goes home so", and the code did
   worse, a watchdog reset that can end at Dell's restore screen. The loader
   doesn't know the voltage is low, writes the card and may raise the clock.)
   Neither card is written in that state. A crash while low
   raises the voltage before its report goes anywhere, or stays the same way.
   The OS's own way up (`lowvolt::up`)
   still ends in the watchdog's reset there.
5. **The first part of the run is steps 2 and 3 without the standby;** only
   its PASS lets the standby begin.

*After its first run on the X51v (2026-12-28,
`docs/reports/runs/2026-12-28-standby-1.md`), three more rules:*

6. **The panel is off before a standby,** light first, then
   `rp_hal_x51v::panel`'s order, and on again after the voltage is back. The
   2700G's picture stopped with the processor: the panel stood still with its
   supplies on, its text fading, until the reset button ended it. A crash or
   the stuck page brings the panel back first, or nothing could be read.
7. **An alarm is written at least a second before the chip stops**
   (`rtc::Alarm::set_ahead`), and the run shows it matching with the chip awake
   before any standby. Set 3 s ahead and followed at once by the standby, it did
   not end it in up to 34 s. Dell's kernel never sets his less than 10 s ahead.
   Whether it never matched, or matched without waking the chip and the reset
   button then cleared the traces, is not known (rtc.md): `RCSR`, `PWER` and
   `RTSR` are logged raw on both sides.
8. **`PSSR`'s STS says whether the chip stood by,** not the 3.25 MHz timer,
   whose count over that standby makes no sense yet: the clock's three registers
   and the timer are logged raw on both sides.
   *(Same day, second run: four standbys, each ended by its alarm on its
   second. `OSCR` starts again from 0, so after a standby every deadline and
   the watchdog's match are set again from the RTC before anything reads it.)*
9. **Every other part on a clock standby stops,** as `rp-power` finds it from
   the loader. "Once" is the standby of 2026-12-28, which left the memory, the
   clocks and both cards' log as they were:

   | Part | Before a standby | Why |
   |---|---|---|
   | Panel and light | off before | rule 6; the light by its duty, 0, not by a pin's level asleep |
   | 2700G | harmless with the panel off, by reasoning | nothing draws; its clock stops with the processor's and its memory is not relied on: the picture is this image's own. Its content after a standby is not checked yet |
   | SD and CF cards | settled before (`cardsink::settle_sd`, `settle_cf`) | no command is left on either as its clock stops; the next writes were taken, once |
   | Sound chip | off before | this image never starts it |
   | Wi-Fi, Bluetooth | off before, by this image: it starts neither | what Windows Mobile left on stays as found; how each takes a stopped clock while on is open |
   | Touch and the battery's meter (SSP1) | harmless | read only when asked, never across a standby |
   | USB to the PC | not known | the device side stops answering; the loader's link came back after once. The dock stays in |

   For the OS each row is asked again, with the part in use.
10. **The outputs whose level asleep (`PGSR`) is another than now** are logged
    for all four words. From the readings of 2026-10-11 and 2026-12-28, of the
    plain outputs in the first two: GPIO4 (a voltage pin, set by rule 2), GPIO22
    (the Bluetooth light's, high to low) and GPIO53 (the panel's, low with it off anyway).
    `PGSR2` and `PGSR3` are read for the first time by the next run. **Whether
    any pin follows `PGSR` in standby is open:** GPIO16, the light's, has a 0
    there, and the photo of the first standby shows the light on.

**Idle's turbo (D2 rule 2) built 2026-12-25:** `rt::idle_turbo_off` drops
turbo around each sleep; in the OS behind `RP_TODAY_IDLE_SLOW` until the
docked `rp-power` run gives the cost of each wake (R858).
The count of time asleep (`rt::count_sleeps`) is a build's own choice too,
`RP_TODAY_SLEEP_LOG` in the OS: with neither, `rt::idle` is the plain idle
instruction it always was.

**2700G asleep (amendment, 2026-12-25; Claude's call; the measurement first,
R659):** while the picture stands still and lies in the chip's own memory,
the 2700G's local SDRAM goes to self-refresh with its clock off and the
system clock to the display PLL (`rp_drv_mbx_display::memsleep`; 2700g.md
"The local memory's sleep"). Windows Mobile does it after ten still seconds
from a polling thread. Ours is to do it as soon as nothing is pending and to
wake before the first write, if the measured way back fits a frame's budget:
a wake the user could feel is not taken. `rp-power`'s parts run measures the
saving and both times on the X51v before the OS uses it.

**When it rests (amendment, 2026-12-25; Claude's call; R740, R372):**
one question with one answer, `rp_kernel_power::rest`, written and
tested on the PC before the sleep itself, which waits for its first run
on the X51v. A finding: in Windows Mobile each driver holds suspend off
in its own way, and asleep on the charger the kernel wakes by a second
road to look at the pack. Ours:

- **Reasons:** unused (never on power), the power button, the battery empty,
  the pack too hot, its latch open, "fully power off".
- **What plays, rings or is being copied goes on** under the first two (the
  screen alone goes dark); the pack's three reasons end it.
- **A card write or a starting radio is waited for,** 3 s at most; with the
  latch open the card alone, 100 ms at most (first figures, to be measured).
- **The clock always wakes it:** for the next reminder, every minute while
  charging (the pack's heat, as often as awake), each hour at the latest.
  An empty, hot or loose pack isn't spent on a reminder.

Nothing calls it yet.

**The standby clock comes over any open app (amendment, 2026-12-26; the
user on kit 21, the radio playing off the dock; R136, R659).** Until then
an open app was only dimmed: it went on drawing, at 624 MHz. Rules:

1. **The clock is all that is drawn.** It is over an app exactly what it is
   over Today, in both looks; nothing the frame adds after its scene shows.
2. **The app is held, not told.** It keeps its place and its page. Its own
   clock ticks once a second at most (Music asks on it whether its song has
   ended), and no answer of it asks for a frame.
3. **The first touch or key only wakes,** as it lands, not as it lifts (a
   finger's ~80 ms of the 100 ms aimed at). The app comes back as it was and
   never hears of that touch, its moves and its lift included.
4. **Sound, a download and alarms go on** as over Today. A film playing puts
   the clock off, as before; a paused one doesn't, and its picture is not
   shown under the clock.
5. **What plays is named on one quiet line** (the pick, 2026-12-26): the
   song's title or the station's name, a longer one fading out at the right,
   nothing when paused or stopped. Only a changed name is drawn, and only
   its own rows.
6. **The processor stays at 624 MHz over an app while anything plays**, off
   by a build switch (`RP_TODAY_SLOW_OVER_APP`) until a run on the X51v with
   the user there has shown no gap in the headset's sound. With nothing
   playing it goes to 208 MHz, as over Today.

**Dell's voltage under the standby clock (amendment, 2026-12-25; approval
that day; R659):** with the standby face up, off the dock's power, no song
and no PC on the USB port, and still so 2 s after the last thing that needed
more, the PLL goes to 208 MHz (2N 2) and the voltage to code `100`. Measured
by `rp-power` on the X51v: 156 down to 119 mA (docs/design/slow-at-rest.md).
A finding: Windows Mobile gets there by sampling the load four times a
second. Rules:

1. **One owner, `rp_hal_x51v::lowvolt`.** Nothing else in the OS writes the
   three pins.
2. **The ceiling is in `clocks::change`.** While the voltage is low, a call
   for a PLL above 208 MHz raises it first, inside the call. No caller has to
   know.
3. **The card and the sound can't be reached low.** Their registers are
   closed after each unit of work (ADR-0016, `hosts`). While the voltage is
   low, the fault that opens them raises it before the touch goes on. So a
   card write at the low voltage takes no rule for anyone to forget.
   (Corrected 2026-12-26, the coordinator's review.) A thread keeps what it
   has open across a switch, and that comes back with no fault, so it never
   goes low while the card or the sound is open for any thread, or was in
   the last 2 s (a transfer goes on after its thread lets go). The hal
   holds this (`hosts::quiet`), not the callers. A switch to a thread with
   one open while low raises it too, and is logged as BAD: it must never
   happen.
4. **Every way out goes up first:** the face leaving, a due alarm or
   reminder (up, then its sound, and up for as long as it sounds), the way
   home, the crash path, and once more in the hand-back to the loader itself.
5. **Pins that don't read back as set: nothing goes on.** The hardware
   watchdog resets the X51v: 91 MHz and the pins in their reset state, as at
   power-on (PXA27x manual, tables 3-2 and 3-31).
6. **Pins not as expected before the first write** (not outputs, another
   function, a code that isn't the found speed's): the voltage is left alone
   for the whole run, and the log says so.

Wi-Fi and Bluetooth may stay joined, as Dell runs them there; the run
attended shows it before any kit. Off by default (`RP_LOW_VOLTS`) until
that run. 104 MHz, any other code, and standby are questions of their own.

**104 MHz at Dell's voltage for it, under the same standby clock (amendment,
2026-12-26; built and tested on the PC only).** Approval, relayed by the
tracking session, to It covers no run on the X51v, no other speed or voltage,
and no kit: each is asked again.

*A finding:* Windows Mobile rests there, 25 of 30 readings at its 47 mA
(docs/hw/battery.md). Its table's entry 1 (`nk.exe` 0x8c506a78 + 0x38, read from
the file's bytes): `CCCR` 0x108, `CLKCFG` 0, 1,050 mV; the routine at
0x8c253238 gives 1,050 (0x41a) as GPIO3, GPIO4 and GPIO38 all low. Its order
(0x8c253354): the clock and then the voltage going down; the voltage, 2,000
units (~2.46 ms) and then the clock going up.

1. **Dell's point whole**, its bus at half the core's clock. Our own 104 MHz
   point keeps the bus at 104: Dell never ran that at this voltage, so neither
   do we.
2. **Down:** the clock straight to it, read back; the pins to `100`, read
   back; GPIO38 low, read back. **Up:** GPIO38 high, the pins to the code
   found, 2.5 ms, read back, then the clock found. Dell writes the three pins
   in turn and passes through codes that are in no table; ours are Dell's
   codes at every step.
3. **A step that fails** goes back to the clock and the voltage found, and it
   isn't tried again in that run. Pins that won't come up: rule 5 above.
4. **Only with both radios off,** as Dell's speed control has it. One turned
   on brings it up to 208 MHz and its voltage. Rules 2 to 6 above hold here
   too, the ceiling at 104 MHz.
5. **Out of reach of any kit:** `RP_LOW_VOLTS_104` builds only for the
   emulator's check or for a run attended; without it the level is refused.

**A battery running out (amendment, 2026-12-26; the tracking session's
decision that night; R707, R740):** off the dock, before any sleep exists.
A finding: Dell's driver forces 0% under 3,450 mV and shows a notice;
nothing is saved for it. Ours (`rp_drv_battmeter::last`, tested on the PC):

1. **The saving comes first, while the card surely has power.** From 10%, or
   from 3,500 mV under load whatever the percentage says, a change goes to
   the card without waiting for a still moment, and the log with every
   reading. The point is measured: the worn X51v wrote its log at 3,455 mV
   under load, the lowest of 182 kept readings on the battery.
2. **A recording ends and is saved at 5%, or at 3,500 mV under load,** on two
   readings in a row.
3. **At 0% only the song and the radios end,** and 0% takes two readings 5 s
   apart. The gauge itself holds that: off the dock its level never climbs,
   so one sag taken at its word stood until the dock.
4. **The dock undoes it at once.** Power's own pin (GPIO11) asks for a
   reading there and then; the reading decides. Bluetooth and Wi-Fi come
   back if they were on; the song goes on if the speaker played it. One that
   played on a headset waits, held: it never comes out of the speaker aloud.
5. **Read more often near the end:** each 10 s from 20%, 5 s when empty or in
   doubt. The worn pack fell 9% a minute: a minute's step could pass from
   over 10% to nothing.

At empty the clock says, lit low for 10 s and for 5 s more at a touch in the dark, then goes
dark (testing showed it on 2026-12-26, relayed; docs/design/empty-battery.md); the sleep after
it waits for its first run.

**What may ring at empty (the ruling, 2026-12-26, 8:49 AM, relayed by the
tracking session): alarms and timers still ring; plain reminders don't.** A
plain reminder that comes due then makes no sound and no light, and shows as
missed once there is power again. The minute the battery ran out is kept with
the records, so this holds even if the power ended first. "An empty pack isn't
spent on a reminder" above now means plain reminders only: the sleep wakes an
empty pack for the next alarm or timer, and lets it ring to its end
(`rest.rs`, `Shell::next_wake`; nothing calls them yet).

**The OS's own sleep, how it is joined (amendment, 2026-12-26; Claude's call;
R740, R372, R659).** The steps and what each still needs are in
[sleep.md](../design/sleep.md). The rules:

1. **One way in.** Only the shell's loop asks `rest`, and only its `Sleep`
   answer reaches `sleep::enter`. No driver sleeps the device by itself.
2. **Every driver says it has let go, or the sleep doesn't happen.** The card's
   writes are out and it is quiet, no DMA channel runs, the sound and radios
   are stopped. A refusal is logged by name and the screen alone goes dark.
3. **A wake is a start for every device.** What the chip lost is put back from
   the record or started afresh, never assumed kept. The 2700G is not read
   until its power is known to be on; both card slots count as changed.
4. **The voltage before the speed.** The core comes back at the bootloader's
   clock; `clocks` raises the voltage first, then the PLL, as at every raise.
   This writes the voltage pins, so the user is told before a run that does.
5. **The clock's alarm is always armed,** an hour at most.

**A still screen is left alone (amendment, 2026-12-27; Claude's call;
R659):**

1. *The look.* With no touch, button or frame for 2 s and no radio, song or PC
   to answer, the loop looks at what has no interrupt every 250 ms, not 50.
   The pen, the buttons and the card slots end any sleep by their interrupts.
2. *The PC on the cable* is known by the PC's own millisecond count (`UDCFNR`):
   standing still for 500 ms and three looks, the cable is out. The controller
   goes on saying "configured" after it is pulled (`today-0303`), which would
   have kept the low voltage off for good on an Axim that had been docked. A
   port whose count never moved is taken at the controller's word: the voltage
   then stays up, the safe way.
3. *The relay's pings* stop with the PC gone, and with one there but silent on
   the battery they come every 15 s after three unanswered.
4. *The living sky rests* 50 to 55 s after the last touch or button and starts
   again softly at the next (docs/design/weather.md).
5. *The measuring build* (`RP_DRAW_RUN`) may ask for 208 MHz at Dell's voltage
   with the home screen lit, and at 104 MHz at Dell's for that (2026-12-28).
   Each run on the X51v needs its own yes.
   *The OS's own code for it* (2026-12-28, `RP_LIT_LOW`, off): any lit screen
   left alone for 2 s, on battery, with no radio, song, recording or PC, rests
   at the standby clock's speed and voltage. A sleep cut short by a finger, a
   button or a card brings both up before the pass begins, so nothing is drawn
   slowly under a finger. In no kit without the owner's yes by name.
6. *The measuring build's two lines* (2026-12-28): the sound's five I2S lines,
   and the Wi-Fi chip's reset, held low as Dell's drivers leave them, each only
   while its chip has no supply by the board's own bits, and put back as found.
   A daily build does neither until each has its own figure.
   *The OS's own code for them* (2026-12-28, `RP_LINES_LOW`, off): each chip's
   driver holds its lines low from its supply's going to its coming, and at the
   start for a chip not powered since the reset, only with the supply off by the
   board's own bit. The codec's output line is an input again before its supply
   comes. Nothing has to be put back on a crash: every way up sets its lines.
   *The rest of the run's savings as the OS's own code, each off* (2026-12-28):
   `RP_CLOCKS_OFF`, the three clocks nothing uses, taken away once as the loop
   begins, each given back by the driver that takes its unit, the first by a
   crash's report; `RP_STILL_DEEPER`, the 2700G's cores stopped (1) and its PLL
   off as well (2) in every sleep of its memory. A PLL that does not lock again
   leaves the chip on the display's clock, and is then never turned off again.
   *The log's lines gathered* (2026-12-28, `RP_LOG_GATHER`, off): while the
   voltage is low they wait in RAM and go to the card together, at 16 KB, at a
   line that says something is wrong, or as the voltage comes up by the OS's
   own step. Written one by one, a line a minute raised it 2 s and more each
   time (draws7). A hang the hardware watchdog ends loses what waits; a crash
   that returns to the loader does not.
7. *The measuring build docked and alone* (`RP_DRAW_DRY`, 2026-12-28): the same
   order with no voltage, clock, line or supply switched; only the light, the
   picture and the 2700G's memory asleep. It cannot be built with the 104 MHz
   pair. It shows the order and gives no battery figure: docked, the gauge does
   not read what the device draws. And in every measuring build a reading waits
   until the memory holds the picture its state asked for.

Rule 0. Windows Mobile's governor samples the load every 250 ms for as long as
it is on, and Linux's tick-less idle still wakes for each driver's timer. Ours
has no sampling: the one look left is as rare as Dell's, does the whole OS's
work, and is what is still to be got rid of (each source given an interrupt).
What it saves is not measured: 10 to 25 mA expected of the home screen's 431.

**Screen off (amendment, 2026-12-27; the owner asked for it to be built;
R1400, R659).** Below the light off lies a level ours never had: the panel
without its supplies and the 2700G with nothing to fetch.

1. *The panel* (`rp_hal_x51v::panel`) goes down and up by Dell's order and
   waits, a step at a time from the loop, which sleeps in between. A way begun
   is ended before the other begins. Only the 3.7" Sharp, only if every supply
   is known to be on and the four pins are plain outputs; else it is left on
   and the log says so.
2. *The light first.* It is out before the first step down and stays out until
   the last step up.
3. *The picture* (`rp_drv_mbx_display::dark`) is no longer fetched once the
   panel is dark, and is fetched again before it comes up.
4. *The memory on the chip* sleeps only inside the loop's own sleep, with
   nothing able to draw, and its waking is read each time. `ODFBPWR` 2, which
   keeps the picture; Dell's 3 forgets it.
5. *A crash* brings all of it back before a word is written on the screen.
6. *`0x14` bit 3* is moved only inside the panel's whole order, never alone,
   and never by a run without the owner there until the X51v has shown the way
   back. It has: down and up in three runs with the owner there, the last
   2026-12-28 (draws7), and the screen came back each time.
   *On the way out* (2026-12-31): the loader and a restart get the panel lit,
   by the whole way up and its waits, before the light. A start that finds
   every supply off, as the end of the way down leaves them, walks the same way
   up; some on and some off is still left alone. Until then a run that ended
   with the screen off left the next one dark (R1498, seen on the X51v).
7. *The OS's own code* (2026-12-28, `RP_PANEL_OFF`, off): the panel follows
   the light. Wherever the shell wants no light at all, the supplies go right
   after it, and come back before it; today that is the empty battery's page
   alone. Worth 30 mA there, measured (59 to 29, draws7). The memory on the
   chip stays awake: it was worth 1 more. Whether the clock page gives way to a
   dark screen after a time is a matter of the look, the owner's.

Rule 0. Windows Mobile waits 60 s by a timer, walks the order inside one call
that waits 80 ms, shuts both memories and draws everything again. Ours can go
the moment nothing is to be seen, sleeps through the waits, and keeps the
picture. It wins nothing until measured; Dell's own screen-off is measured in
the same visit (`rp-wmstates`).

**The savings in a kit (amendment, 2026-12-28; the owner's yes that day, by
name for each; R659, R1400).** On in kit 23, if the emulator's run with all of
them passes: Dell's 1,163 mV at 208 MHz and his 1,050 mV at 104 MHz; the three
unused clocks off; the 2700G's cores, main PLL and memory asleep on a still
screen; the sound's and the Wi-Fi chip's lines low while they have no supply;
the panel off with its light; the low clock under a lit, still screen; the
log's lines gathered. This replaces "in no kit" above for these and for nothing
else: processor standby, full sleep, 91 MHz, the panel's serial words, the
charger and any other voltage stay out. (Since 2026-12-30 two of those words are
in, register 0 at `0F` and `0D`, for the standby clock alone: "8 colors" below.)

1. *One line of code says which* (`rp_hal_x51v::savings::ALL`); one that fails
   its check is taken out of it alone. `RP_SAVINGS=0` builds without any, and a
   measuring build has none, as it switches each by itself.
2. *None before the OS is up.* All are off at every start until Today is up and
   still, 8 s and later. The OS then writes a mark on the card
   (`RetroPane/savings.bin`), and only with it written are they allowed. No
   card, or a card that refuses the mark: none in that run.
3. *A start they spoil.* The mark goes 2 minutes later. A start that finds it
   still there runs without them and says "Battery savings off" on the screen
   and why in the log; the one after tries again. Two in a row: off for as long
   as that kit is loaded. A reset by hand in those 2 minutes counts as spoiled:
   it cannot be told from a hang, and costs one start without them.
4. *Off by hand, with no new load:* any file named `RetroPane/no-savings.txt`
   on the card, seen at the next start.
5. *What must end first.* The voltage never goes down with the card or the
   sound open for any thread or within 2 s of either, and an opening raises it
   before the first access; the gathered lines go to the card on a crash, on
   the empty battery's page and whenever the voltage comes up. A hang the
   hardware watchdog ends loses the lines that waited, 16 KB at most.
6. *What it does not catch:* a freeze after the first 2 minutes leaves no mark.

Rule 0. A PC's safe mode waits for a person to hold a key, and Windows Mobile's
power manager is on from its first instruction, so one that hangs, hangs at
every start. Here the start itself leaves the evidence, one small write, and the
next one acts on it with nobody asked.

**8 colors (amendment, 2026-12-28, R136; found and built 2026-12-30, in no kit).** The clock
page has so far kept the panel in its full 18-bit mode; the 8-color mode is a
pin (`CO`) whose driver is not known. A build of its own (`RP_EIGHT_COLORS`)
tries it with **two words** to the panel's timing chip, a color ramp on the
panel and the battery's meter read for 20 s before and 20 s after each; the
panel goes off and on by Dell's order in between.

- Register 5 alone (its spare outputs), refused anywhere else in
  `panel::try_word`: all low, then all high. The panel shows every color today,
  so `CO` is high; an output that holds it lets it go at "all low", and "all
  high" puts it back. 3 and 4 switch the supplies in the Zaurus's chip of the
  same kind, 1, 2 and 7 its phase, light and polarity (docs/hw/cpld.md).
- Taken out the same day, of thirteen planned: each output by itself (it can say
  no more than the two), register 0's four unknown bits, and the half
  resolution, whose lines would run at twice the panel's rated rate.
- **What it may do to the panel.** `CO` may be high or low by the data sheet,
  and no supply is touched: those are the CPLD's. Not known: that the chip is
  that kind (register 6 alone matches), and what else its spare outputs might
  hang on. An output on the panel's alternating drive would leave a shadow of
  the picture, which 20 s should not make lasting. Lasting harm is unlikely
  and can't be ruled out without the board's drawing.
- Register 5's value at the start can't be read or known. The panel off and on
  may put it back, the Axim's power gone does.
- **What it may gain.** The panel's own supplies take 44 mW by the data sheet,
  95 at most (12 to 30 mA at the battery with the converters' loss, against the
  18 white and 30 dark measured). The gray levels' amplifiers hang on its 5 V:
  27 mW, 55 at most, so 8 to 17 mA is the most the mode can take off; the data
  sheet gives no figure for the mode itself.
- Only with the owner there, told all of this, on a yes to this test by name.
- **Run on the X51v 2026-12-28, three times, on the owner's yes each time:
  neither word does anything** (filmed, twelve turns: the same picture; 656
  against 652 mA). The panel is as it was. Register 5 is closed.
- **GPIO106 next (2026-12-30; a search, in no kit).** Of every output of the
  processor and the board's chip it is the one left high with no owner
  (docs/hw/cpld.md, "What holds the panel in all its colors"). The same build
  now puts it low and high, twelve turns of 10 s, the ramp up and the meter
  read under each; it ends high. The register 5 words are taken out. No supply,
  voltage or clock is touched. The risk is that the pin is another part's: that
  part would see its line low for 10 s at a time. It is refused unless found a
  plain output, high; a crash or any reset puts it high again. The owner there,
  on his yes to this test by name.
- **GPIO106 is closed (X51v, 2026-12-30): low, the screen went dark at once and
  the device needed a reset** (docs/reports/runs/2026-12-30-pin106.md). It is
  never driven low again; its code is gone from the build.
- **Register 0's four unknown bits (2026-12-30; a search, in no kit).** Taken out
  on 2026-12-28 as unknown; back because nothing better known is left and the
  owner takes the risk to the device. In the Zaurus's chip register 0 picks the
  resolution, and the panel's pin for that (`MO`, 58) is `CO`'s neighbor (57), so
  a chip that drives one may drive the other: a guess, at about one in ten. Each bit alone, then none, 10 s each, twice; "none" is a try of its own, as
  a bit set at the start may hold `CO` high. Bit 0, the resolution, stays 0: its
  half rate would run the lines at twice the panel's rate. Risk: a dark or torn
  picture until the next word, and a chip whose start value only the power gone
  brings back; lasting harm unlikely, not ruled out. The other registers stay
  shut: 3 and 4 may switch the panel's supplies in the wrong order. The owner
  there, on his yes to this test by name.
- **Found (2026-12-30, filmed): register 0 at 0 is the 8-color mode**, at half
  the size, upside down and mirrored
  (docs/reports/runs/2026-12-30-register0.md). Bits 2 and 3 turn the picture
  over, so the start value has both; one of bits 0 and 1 is the size, the other
  the colors. Next, bit 0 too: `0F`, `0D`, `0E`, `0C`, `1F`, `1D`, 8 s each,
  then `0F` and `0D` by turns under the meter. The panel off and on at the end
  brought the usual picture back twice. The owner there, on his yes to bit 0 by
  name.
- **Whole and the right way up (X51v, 2026-12-30): register 0 at `0D`**, `0F`
  with every color (docs/reports/runs/2026-12-30-eight-colors.md). It
  saves about 2.6 mA, near 1% (docs/reports/runs/2026-12-30-eight-colors-draw.md).
  Its price is the letters' smooth edges. **The owner picked it for the standby
  clock** from both pictures (2026-12-30,
  docs/design/mockups/standby/clock-8-colors.png, B).
- **Built (2026-12-30):** the clock's page comes first, drawn for 8 colors (all
  white, nothing fading), then the word; on the way out the word comes first,
  then the page. So no page made for every color is shown in 8. Every color is
  sent at each start's first pass, before the panel's supplies go down, on a
  crash and on the way to the loader, since the panel keeps its word over a
  warm restart. Not with the picture darkened below full (white would fall
  under the panel's threshold of a half), nor with the savings refused. Shown
  in the emulator (`emu-still alarm`), and by the log on the X51v: 39 times in
  and out in a run by itself (2026-12-31,
  docs/reports/runs/2026-12-31-clock-soak.md). Not yet seen by eye.
- Found, it is measured on black and on white before the clock page's colors
  are settled, and used there only, with a page made for 8 colors.

Rule 0. Dell never uses the mode; a panel that drives each dot on or off needs
no gray levels made for it, so it can only cost the same or less there. What it
saves is measured, not assumed.

### D4: timestamps: CP14 cycle counter where it fits, OS timer as the time base

- **Wall time and deadlines stay on the OS timer** (OSCR0, 3.25 MHz, from
  the 13 MHz crystal). It doesn't change with the core clock and doesn't
  stop in idle.
- **The cycle counter for short intervals and profiling.** The trace ring
  (item 54), benchmarks and lock-hold and IRQ-latency measurements use
  `CCNT`. It costs ~1 cycle to read, against 846 ns. It counts core cycles,
  so it changes rate with turbo and stops in idle. The kernel therefore
  records each point change and idle entry in the trace (an "epoch"), and
  converts cycles to time only within an epoch, at that epoch's
  `core_khz`. `clocks::measure_core_khz` checks that relation on the device.
- Wakes through standby and sleep use OS timer channels 4-11 clocked at 32
  kHz, or the RTC. The 3.25 MHz timer stops there.

### D5: drivers across clock changes

| Driver | Clock it runs on | Effect of a change | What it does |
|---|---|---|---|
| SD/MMC, USB, UART, I2S, I2C | peripheral PLL (312 / 48 MHz) | none: only the core PLL relocks | nothing |
| DMA (SD, I2S ring) | system bus | stalls while SDRAM self-refreshes during a relock (µs: measure) | nothing if the relock is shorter than the I2S FIFO's drain time; measured in step (a) |
| 2700G (display, 2D, 3D) | its own PLLs; the bus to it is static memory CS3 (`MSC1`, counted in memory clocks) | at points below 208 MHz the bus is slower, never faster (no point raises the memory clock above 208 MHz) | nothing for safety; the flush speed per point is measured (`vram_write_256k`); timings could be retuned per point later (items 68/75: the memory and CF timing sessions) |
| CF (PC Card timings `MCxx`) | memory clock | slower below 208 MHz, never faster | as the 2700G |
| PXA LCD controller | — | off on the X51v (the 2700G drives the panel) | WM's `LCCR3`/`LCCR4` rewrite on each change is dropped |

So no driver needs a "clock change" notifier. The power service makes
changes only from the idle path, with interrupts masked. A relock is
refused while an isochronous stream (audio) has less FIFO margin than the
measured relock time.

### D6: voltage (vote V2)

Raise first, wait `RAISE_SETTLE_US` (2.5 ms; WM's ~2.46 ms, the real slew
unmeasured), then the faster clock. Going down: the slower clock first,
then the lower code. **No code below WM's for a frequency**, until a stress
test (step c and later) shows margin. Undervolting is possible (the codes
are coarse and Dell validated them for every unit), but its failure mode is
silent corruption. V2 asks whether to try it.

### D7: the flash-boot end state

The boot code (Phase 2 launcher, later the flash boot) sets the 624 MHz
point and code `111` itself, before anything else runs, from the reset
state's 13 MHz/91 MHz. From then on the power service (D2) owns the clocks.
On the SD-card stage the same code runs over whatever WM left
(`clocks::save` / `restore` let test images put WM's state back on the
way out).

## Proposed amendment (2026-12-26): D8, the board before the first driver

> **Proposed, not accepted.** The coordinator reads it before any code. The
> plan, with every value and its proof: docs/design/flash-start.md (R740).

D7 sets the clock for a start from flash; nothing sets the rest of the
board. Drivers rely on pins, bus timings and the 2700G as Windows Mobile
left them.

1. **One table** holds the board's pins, bus timings and the 2700G's start,
   in `hal/x51v`, applied once before the first driver. A driver that sets
   its own pins today goes on doing so.
2. **A start after Windows Mobile, or an unsure one, writes nothing:** the
   table is compared and each difference logged. Only our own flash entry,
   on a board that reads as an X51v, may write, and then only what differs.
3. **A value goes in only as recorded on the X51v,** or from our own code
   proven there. Dell's code alone is a finding: such a value is read and
   logged until recorded.
4. **Never in it:** the SDRAM's registers and pins, the charge rate, the
   board's reset pin, any pin whose job isn't known.
5. **Only with approval, each by itself:** the core clock and voltage (D7),
   the panel's VCOM and supplies, any CPLD write. The CPLD can't be read
   back, so writing one bit writes its whole register.
6. **Our saved CPLD table is not believed on a start from flash:** the chip
   was cleared by the reset, the RAM may not have been.

## Device tests

| Step | Image | Question | Status |
|---|---|---|---|
| (a) | `rp-clocks` v1 | Is each point really what the cycle counter counts? Does SDRAM survive every change (3 MiB kept, 256 KiB fresh)? What are CPU, SDRAM, SRAM and 2700G speeds at each point? How long do a turbo switch and a relock take? Do the clocks come back as found? | built, emulator passes (`cargo xtask emu-clocks`); waiting for the device run |
| (b) | `rp-clocks` v2 | Turbo on demand in the threads image: turbo on when runnable, off in idle; latency of the first instruction after wake at 208 vs 624; thread-switch and IRQ latency at a fixed 624 MHz | after (a) |
| (c) | `rp-clocks` v3 | Each idle depth's wake cost; break-even times; current draw by battery percentage over time at each depth (screen off) | after (b); needs a battery readout (the gauge is unknown: `battdrvr.dll` and CPLD `0x1A`/`0x1E` are the leads) |

Each image is guarded by the loader's soft run limit (FIQ, so it fires
with IRQs masked too). Its fault and panic paths put the clocks back
before the crash report. A fault after a voltage raise leaves the higher
code, which is safe.

## Votes

**Decided 2026-10-15 by hand, as recommended:**

- V1: race to idle ("sprint, then rest");
- V2: no undervolting; Dell's voltage codes stay for now;
- V3: 624 MHz while the screen is on;
- V4: WM's 624 MHz set-up (A = 1) if `rp-clocks` shows it clean and
  faster, with the manual's (A = 0) as the automatic fallback.

The questions as they were put:

- **V1 (policy):** race to idle with turbo on demand and voltage drops only
  for long idles and declared background work (**recommended**), *or*
  load-sampling frequency scaling (like Linux ondemand / WM's automatic
  mode). Pros of the recommendation: fastest response, simplest, no
  sampling timer (keeps tickless), and energy as good or better at fixed
  voltage. Con: it needs the scheduler to know "background" (a task flag).
  Pros of sampling: no task flags. Cons: latency spikes, a periodic timer,
  and wasted energy in the ramp-up.
- **V2 (undervolting):** keep WM's voltage codes (**recommended for now**),
  *or* stress-test one code lower per point. Pro: battery. Con: silent
  corruption risk, and weeks of stress testing per point.
- **V3 (624 MHz while the screen is on):** **recommended**: the UI never waits for
  a clock ramp. The alternative is 520 MHz at code `110`: 17% slower, for
  about 25% less energy per unit of work (V² by Dell's voltage labels, 1.364
  against 1.574 V; the real rail voltages are unmeasured).

- **V4 (which 624 MHz set-up):** the manual's table 3-7 lists 624 MHz for
  the C5 stepping (this unit: `CP15 ID 0x69054117`) only with `CCCR` A =
  0, which puts the memory clock at 104 MHz. SDRAM stays at 104 MHz either
  way, but the static buses run at half speed, the 2700G's among them.
  Windows Mobile runs A = 1 (memory clock 208 MHz) on this unit every day,
  and Linux's table carries it, but the manual doesn't list it
  (docs/research/memory-timing.md, open question 4). `rp-clocks` measures
  both (C2 `624` and `624m`). **Recommended:** A = 1 if the device run
  shows it clean and measurably faster (2700G writes, chases), with the
  manual's A = 0 as the fallback the boot code can drop to. Pro: the faster
  bus. Con: it is outside Intel's published table, though it has years of
  use behind it.

## The four lenses

| Lens | Effect |
|---|---|
| 🔁 Iterate | Every point measured on the device by the cycle counter, with SDRAM integrity checks (`rp-clocks`). The policy's thresholds (break-even times) come from measurements in step (c), not guesses. `clocks` is host-tested (decode, legality, refresh rule, `MDREFR` ordering) and `vcore` too. |
| ✨ Modernize | Race to idle driven by the tickless scheduler's knowledge (runnable, next deadline) instead of 2005-era load sampling. A cycle-counter timestamp for the trace ring. Refresh derived from the SDRAM rule. Voltage tied to declared intent (background tasks), not guessed from load. |
| 🗄️ Legacy support | WM programs that call `SetProcessorPowerMode` / KernelIoControl `0x0101010D` (AximSDK) can be served by the CE personality as hints (fixed modes → minimum point) without giving them the clocks. Nothing a legacy program can do changes the policy's safety rules. |
| ⚡ Better / faster | 624 MHz always available with the bus at 208 MHz (WM sometimes ran at 520). Turbo switches without a relock. Thread-switch and benchmark numbers become comparable across boots. Idle drops voltage and the PLL, which WM never did (its idle kept the clock). |

## Hardware limit or choice?

- 624 MHz maximum, 208 MHz bus, 104 MHz SDRAM: **chip limits** (manual).
- The voltage pins and codes: **board wiring** (GPIOs) is a limit. Which
  code per frequency is **Dell's choice**, tested on their units. We keep it
  for now (V2).
- 624 as L16 x 2N6 with the bus at 208: both WM and Linux chose it. It is
  also the point the arithmetic says is best (D1), so it is a measured
  choice, not imitation.
- WM's idle without a clock change and its load-sampling automatic mode:
  **software choices**, replaced (D2).
- The 2.46 ms voltage settle, `PSLR 0xCC400004`, `PCFR 0x5031` and WM's
  wake masks: **findings to work** (imitation-audit rule), counted below.

Copied values still open (count: 6): voltage codes per frequency, the 2.5
ms settle, the DB2-clearing order, `PSLR`, `PCFR`, the sleep wake masks.

## Alternatives considered

1. **Leave WM's clock** (today): it varies by boot (520 or 624) and doesn't
   exist on the flash boot. Rejected.
2. **L24 x 2N4 for 624 MHz:** run 312, but the bus drops to 156 MHz (fast
   bus is illegal above 208), slowing SDRAM and every 2700G write by a
   quarter. Rejected by arithmetic. Step (a) can measure the difference if
   wanted.
3. **Load-sampling frequency and voltage scaling** (ondemand-style): see V1.
4. **13 MHz deep idle as the long-idle state:** stops SD, USB and audio. It
   is beaten by standby for the screen-off case (D3). Kept as an option if
   standby's wake cost proves too high.

## Consequences

- Benchmarks get a known clock. perf.md's rows are re-measured at 624 MHz
  in step (a).
- The kernel's idle path gains the power service's decision (D2/D3). The
  scheduler gains a "background" task flag (V1).
- Battery measurement needs a gauge driver: a new RE lead (`battdrvr.dll`).
- The QEMU fork models the clock arithmetic and the cycle counter, or lists
  them (docs/hw/emulator.md, "PXA270 clocks").

**`rp-clocks` version 3, run 1 (2026-10-18 ~00:20, unattended with
approval; `local/rp-clocks-run3.txt`):** sent and started; it never
returned to the loader. The hardware watchdog reset the Axim to Dell's
restore-factory-settings screen (the user pressed Mail and started the
loader). No run log survived (the loader's in-memory log is lost in a
reset; `CRASHLOG.TXT` holds only its 45-byte header), and Windows Mobile's
boot overwrote the breadcrumbs in 2700G memory. So which step stopped it
is unknown. **Measurement only; the next step is the decision.** Options:
run it again with watched the stripes (one per step, painted before each
change) and counting them; or keep the breadcrumbs somewhere a reset can't
clear them (the PXA's internal SRAM or the card) before running again.

**Why it hung, likely (2026-12-25, `np-docked`'s card log):** `rp-power`'s
docked run also never came back, and its log shows it stopped before any
clock change: in its first timed sleep, right after reading the power
manager's registers with `clocks::power_snapshot`. Every X51v run known to
have made those reads hung (version 3 above, its three C2b runs, this one);
run F skips them and returned. So the 104 MHz step is no longer the suspect
it was. The eleven registers the loader never reads are out of the snapshot
(quality audit C126). 104 MHz itself has one trip on the X51v behind it
(`power-0002`), so `rp-power` goes there only with `RP_POWER_104`,
attended.

