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

Rule 0. Windows Mobile's governor samples the load every 250 ms for as long as
it is on, and Linux's tick-less idle still wakes for each driver's timer. Ours
has no sampling: the one look left is as rare as Dell's, does the whole OS's
work, and is what is still to be got rid of (each source given an interrupt).
What it saves is not measured: 10 to 25 mA expected of the home screen's 431.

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

