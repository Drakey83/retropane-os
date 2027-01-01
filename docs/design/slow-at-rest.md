# Slow and low while nothing moves (R659, ADR-0031)

**Status: the decision was yes (2026-12-25).** That covers 208 MHz at Dell's
voltage for 208 MHz with the standby clock up, in this order: the code, a
test run with the user at the Axim, then a kit. The run still waits for the
user's "ready".

## The decision (yes, 2026-12-25)

**May RetroPane itself run the processor at 208 MHz and Dell's voltage for
208 MHz while its standby clock is up?** Only that speed and that voltage,
the pair Windows Mobile uses on every X51v. A yes covers, in this order: the
code, a test run with the user at the Axim, then a kit.

- **What the user gains:** about 42 mA less with the standby clock up
  (measured in a test program: 161 down to 119 mA), and nothing slower that
  the user can feel: a touch waits about 3 ms more, a fifth of one frame.
- **The risk:** if some path speeds the processor up before the voltage is
  back, it can freeze or work out something wrong, and a wrong result could
  reach a file on the card. So a card is never written while the voltage is
  low, and one piece of code owns both changes. The voltage is Dell's own and
  below normal, so it can't overheat or overload a part.
- **If it goes wrong:** a freeze ends in the safety reset, which stops at
  Dell's restore screen: Mail for No.
- **Settled since, on paper:** the safety reset starts the processor slow and
  lets go of the voltage pins, as putting the battery in does (below).
- **Only off the dock at first:** docked, the USB link to the PC never rests,
  so the voltage stays normal there.
- **Not asked now, each its own question later:** 104 MHz, any other
  voltage, standby.

## What was measured (`power-volts-0001`, 2026-12-25)

| Step, the light and its driver off, the radios off, asleep | mA | Less |
|---|---|---|
| 624 MHz, turbo off while asleep | 161 | |
| 208 MHz by the PLL | 156 | 5 |
| Dell's voltage code for 208 MHz | 119 | **37** |

The 2700G's memory was awake in all three. Asleep it saves 25 more, measured
at the higher voltage, and its cores 2: **92 to 94 mA together is a sum, not a
measurement.** Windows Mobile: 47 (2026-12-26, docs/hw/battery.md; 50 before).

## The budget: from our best to Dell's 47 mA (2026-12-26)

Still, the light off, the radios off, on battery, nothing running. Ours is the
bare test program (`power-volts-0001`, `power-normal-0001`, both 2026-12-25),
**never yet the whole OS**, which can only draw more.

| Step | mA | Left | How we know |
|---|---|---|---|
| Test program, light and its driver off | | 165 | measured |
| Extra clocks (debug port, sound, USB host, I2C, bit 24) off | 1 to 2 | 163 | measured |
| Turbo off while asleep | 2 | 161 | measured |
| Processor's main clock at 208 MHz | 5 | 156 | measured |
| Dell's own voltage for 208 MHz | 37 | **119** | measured: our best single reading |
| 2700G's memory asleep | 25 | 94 | measured, not together with the four above |
| 2700G's cores stopped | 2 | 92 | the same |
| 104 MHz at Dell's voltage for it | 10 to 25 | 67 to 82 | **estimate.** Windows Mobile rests there; ours never measured; needs approval |
| **Not explained** | **20 to 35** | 47 | nothing measured accounts for it |

**Measured and worth nothing, 0 to 1 mA:** the sound chip and its amplifier, the
infrared part, the CompactFlash slot with its card, Wi-Fi and Bluetooth once
off (they were off already).

**What Windows Mobile has off or lower at 47 mA and we don't:**

| What | Worth |
|---|---|
| Clock and voltage: 104 MHz, `000` | the estimate above |
| 2700G's memory and its clock | 25, measured; built, off in the OS |
| Board's USB power (`0x1C` bit 3: `0004` there, `000C` ours) | **never measured** |
| The USB cable: out there, in for our runs | **never measured** |

**Where the unexplained part can be,** none proven: the USB power and the
cable; the SD card (its log is written during our runs, and held in memory
during Windows Mobile's); the two that were never measured together saving
more or less than their sum; the two gauges differing by a little.
**It is not a part left running all the time, likely:** busy and with the light
taken off, ours comes to about 333 mA and Windows Mobile to about 389, so what
is missing goes down only at rest (worked out from two runs, not measured).

**The whole OS** adds its own wakes on top: the clock's once a second, the pen
thread's look, the network's. No reading of it still with the light off exists.

## The floor, part by part (2026-12-27)

On battery, light and radios off, everything that can sleep asleep.

| Part, at its lowest | mA | Mark |
|---|---|---|
| Our best single reading (208 MHz, its voltage) | 119 | measured |
| less the 2700G's memory asleep | -25 | measured, at the higher voltage |
| less its cores stopped | -2 | measured, the same |
| less 104 MHz at Dell's voltage | -10 to -25 | estimate |
| less the board's USB power | 0 to -15 | guess, never measured |
| **Floor awake** | **52 to 82** | worked out |
| Windows Mobile's floor | 47 (78 and 90 in two other runs) | measured |
| less the 2700G's core clock source stopped | a few | guess |
| less the processor in standby between wakes | -15 to -35 | estimate: the processor's supply at 104 MHz is worked out as 18 to 36 |
| **Floor in standby** | **about 20 to 60** | worked out |

So matching Windows Mobile needs 104 MHz with everything else; clearly
beating it needs the standby step, which Dell never takes. Each lies behind
the owner's yes. Lit, the light is most of the draw and is the same lamp in
both: there ours wins only by the rest of the board.

## The visit that measures the whole OS (`RP_DRAW_RUN`, written 2026-12-26, run 2026-12-27)

One build, off in every kit (`shell/today/src/draws.rs` the order,
`image/draws.rs` the switches). Each state settles 20 s and is read for 24,
every 2 s, with nothing written to the card meanwhile.

**Run on the X51v on 2026-12-27** (`draws`, log
`local/cardlog/draws-20261227-2340-read.txt`, both radios off, out of the dock;
the emulator checks not run first). True mA, the mean of 10 readings; in
brackets the mean without the highest one, which in most states looks like the
gauge still holding the state before (not proven):

| # | mA | What it adds | Windows Mobile |
|---|---|---|---|
| 1 | no figure: one reading (206) | | |
| 2 | 380 (378) | the home screen lit, nothing saved | 196 |
| 3 | 147 (146) | the 2700G's memory asleep: 50 less than state 8 | |
| 4 | 149 (146) | the USB power off: nothing | |
| 5 | 115 (113) | 208 MHz at 1,163 mV: 34 less | |
| 6 | **83 (79)** | 104 MHz at 1,050 mV: 32 less | **47** |
| 7 | **254 (254)** | the home screen lit, all but 104 MHz: 126 less than state 2 | **196** |
| 8 | 197 (197) | light off, nothing saved | |
| 9 | **49 (44)** | state 6 and the panel's supplies off: 34 less | **30** |
| 10 | no figure: the 2700G's memory never slept | see docs/hw/2700g.md | |

**Not met.** Like for like, light off is 83 against 47 and the home screen 254
against 196, and with the screen off 49 against 30 (`rp-wmstates` the same
night). Its gauge took about 20 s to settle there, so ours, read from 15 s on,
may stand a little too high. The panel came back by itself with the
picture right. Since then the first state asks for its next reading itself, and
a state settles 20 s, not 15.

Rule 0: the first plan had each saving alone and then all of them, nine
states, the cable in for one of them. This one adds one saving at a time, so
each difference is one part's and the last figure is a measurement, not a
sum; and it is one trip out of the dock.

| # | State | Answers |
|---|---|---|
| 1 | light off, nothing saved | the whole OS, never read |
| 2 | the home screen, light at 137 of 216, nothing saved | against Windows Mobile's 196 |
| 3 | light off, the 2700G's memory asleep | that part, at the OS's 149.50 MHz |
| 4 | and the board's USB power off | never measured |
| 5 | and 208 MHz at Dell's voltage for it | the first time beside the two above |
| 6 | and 104 MHz at Dell's voltage for it | **against Windows Mobile's 47** |
| 7 | the home screen, light at 137, all but 104 MHz | against 196 |
| 8 | as 1 | whether anything drifted |
| 9 | as 6, and the panel's supplies off | against Windows Mobile's own screen off (`rp-wmstates` step 4) |
| 10 | and the 2700G's memory on its chip asleep | that part |

9 and 10 are last because the panel's way back has never been seen on the
X51v: by then every other figure is on the card.

Beside each figure the log says how many readings found the pins and the clock
as asked and how long the 2700G slept: a saving that never came on is `BAD`,
not a zero. After each state come the PXA270's registers and the loop's time by
its parts.

**What it changes, each needing the owner's yes by name** (`draws::Allowed`;
a state not allowed is passed by, and nothing in the build does it):

| Change | Yes so far |
|---|---|
| 208 MHz at Dell's 1,163 mV under the standby clock (5) | the standby clock: 2026-12-25; the run itself waits |
| 208 MHz at that voltage with the home screen lit (7) | this run, the owner there (2026-12-27); not a kit |
| 104 MHz at Dell's 1,050 mV under the standby clock (6) | the same; not a kit |
| The board's USB power off, `0x1C` bit 3 (4 to 7) | the same; not a kit |
| The 2700G's memory asleep (3 to 7) | ran in `rp-power`; the run waits |
| The panel's supplies off and on in Dell's order, `0x12` bits 0 to 3 and `0x14` bit 3 (9, 10) | the same; not a kit |
| The 2700G's memory on its chip asleep, `ODFBPWR` 2 (10) | the same; not a kit |

No charger change, no standby, no sleep, no speed over 624 MHz.

**How it ends.** After the last state, at the dock's power, at 3,550 mV, or
after 3 minutes' wait for the power or the cable; 13 minutes at the very most.
A state that failed is `BAD` in the log and the run goes on. With 104 MHz in it
the build is one the owner watches (`RP_OWNER_PRESENT`). rp-today never puts the
safety reset off, so a freeze ends by itself. A crash raises the voltage
and wakes the 2700G's memory first (`clock_put_back`); the loader's start puts
the light and `0x1C` bit 3 back (`board.rs`).

**His steps** (about 8 minutes; the build keeps both radios off):

1. Twenty seconds after the home screen is up, lift the Axim out of the dock and lay it down. Don't touch it. If the light
   comes full on, the cable is still in: lift it off.
2. The screen goes dark and lights up by itself, three times; the third time it
   stays (it may be the dim clock): into the dock.
   Dark for more than four minutes on end: press reset.

Before it, in Windows Mobile, `rp-wmstates` once more (about 3 minutes, out of
the dock): the same X51v on the same day, and the registers of its lowest state
never read (docs/hw/battery.md, "What is missing").

## Where the rest is (after the run of 2026-12-27)

Light off 83 against 47: 36 mA. Home screen lit 254 against 196: 58 mA.
Biggest first; every figure in this table is an **estimate** but the first.

| Part | Light off | Lit | How it can be settled |
|---|---|---|---|
| 104 MHz at its voltage (already in the 83) | 0 | about 32 (**measured** with the light off) | state 7 with it; not built for a lit screen beyond the test |
| The processor waiting in idle, its clocks on: standby instead | 15 to 35 | the same at most | written, never run (ADR-0031, "The way into standby") |
| The 2700G's PLL at 149.50 MHz, locked while it sleeps; Dell's rests at 99.67 | not measured | not measured | the PLL off at rest: a step of its own |
| The 2700G's memory on the chip | not measured | nothing: the picture is in it | its fixed wake (docs/hw/2700g.md) |
| The card | not measured | not measured | the same card in both, so probably no difference |
| The home screen's own wakes | nothing | a few | `emu-wakes` after `025420710` |

- **The board's USB power is ruled out:** 0 (147 with it on, 149 off).
- These don't add up to a promise: light off, the known parts may not reach 47.

**Ruled out as the big part:** sound, infrared, the CompactFlash slot, the
radios (0 to 1 mA each), the extra clocks and turbo (2 each), the 2700G's
cores (2). Dell's light driver changes the light alone, by its code: no other
board switch goes with it (a read of its functions, not of every caller).

## What the OS needs

**Down once, not at every sleep.** The standby screen already does all its
work at 208 MHz (turbo off, R136). So the voltage goes down when that screen
settles and comes up when it leaves. Doing it around each sleep would lose:
2.5 ms awake for each way up costs what about 18 ms of the saving gives
(estimate, at the busy draw of 624 MHz), and the loop sleeps 50 ms at most,
often 1 to 16.

| Step | Order |
|---|---|
| Down | nothing in the "never" list under way; the PLL to 208 MHz (2N 2); read back; then the voltage pins; read back |
| Up | the pins to the code found; 2.5 ms; read back; then the PLL; read back; then the light, the frame, the song |
| Can't come up | nothing goes on at 624: the hardware watchdog's reset, as the test run did it |

- **The PLL, not turbo alone.** With 2N at 2, turning turbo on still gives
  208 MHz, so a stray turbo switch (every sleep has one) can't overrun the
  voltage. With turbo only off, one stray bit would mean 624 MHz at 1,163 mV.
- **One owner.** `clocks::change` and `restore` are the only roads to a
  faster clock. They raise and read back the voltage themselves, so no
  caller can forget it.
- **The card and the sound raise it themselves.** Their registers are closed
  after each unit of work (ADR-0016). The fault that opens them again raises
  the voltage before the touch goes on, so there is no list of places to
  keep right.
- **Every way out goes up first:** a touch, a key, a reminder, a game's
  start, a crash report, and the hand-back to the loader, which every program
  leaves by. A program that can't raise it never gets there: the watchdog
  resets the X51v.

**What may run while low.** The bus, the RAM and the 2700G's port stay at
208/104 MHz, the same as at 624, so no timing changes. Dell runs Wi-Fi and
Bluetooth at this very point: it is the floor with a radio on.

| | First version | Why |
|---|---|---|
| Keys, touch, the clock face, timers | yes | the standby screen's own work |
| Wi-Fi and Bluetooth joined, nothing sent | yes, after the test run shows it | Dell's floor; ours never ran them so |
| Sound, a headset's music | no | the change stops the RAM for a moment, and how long is not measured |
| Card writes, USB transfers | no | a wrong result must never reach a card |
| Apps, films, games | no | they need 624 MHz |

**A reset while the voltage is low** (asked by the loading session,
2026-12-25). First the bootloader starts, then Windows Mobile, then our loader
from inside it.

| | What is known |
|---|---|
| Windows Mobile's own start | **Safe (code).** Its record of the voltage starts at zero (`0x8C53DEBC`, zero-filled), so its first change always sets the pins and waits ~2.46 ms before the clock goes up (`0x8c248440`, `0x8c2533c8`), whatever they were |
| Our loader | Starts after that. It never changes the clock itself, and no program hands the X51v back low (below) |
| Dell's bootloader | **Meets a state it knows** (the watchdog's row). What it does then is not known: we have no copy of its code (it is not in the `.nb0` files), so neither the pins it sets nor the speed it runs at. Windows Mobile's kernel sets the three pins' levels and we found no place where it makes them outputs, which suggests the bootloader does (inferred) |
| The pins between a reset and the bootloader | All take their reset state, and the core starts at 91 MHz (Intel's manual, below). What the regulator gives then is the board's wiring: not known, but it is what the bootloader starts on after every battery change |
| The reset button | **Likely safe (inferred):** Windows Mobile sits at this very speed and voltage when still (measured), so a press then is an everyday event |
| An emptied battery | **Likely safe (inferred):** nothing keeps the pins, so it starts as after any battery change |
| The watchdog's reset | **The same start as a battery change, by Intel's manual:** the pins, the clock registers and every register of the pins' controller take their reset values, exactly as at power-on. Not yet seen here from a low voltage |

**The check on paper, done** ([PXA27x Developer's Manual](https://docs.toradex.com/100211-colibri-arm-som-pxa270-technical-reference-manual.pdf),
280000, read 2026-12-25):

| Reset | Pins | `CCCR`, `CCSR` | Core after it |
|---|---|---|---|
| Power-on, the reset pin | reset state | reset | 91 MHz (L 7, 2N 2: Table 3-31) |
| Watchdog | reset state (3.4.5.1, Table 3-2) | reset | 91 MHz |
| GPIO1 | reset state (3.4.6) | **kept** | as it was |

- The watchdog also drops `PWR_EN` and `SYS_EN`, with a power-on's timing
  (3.4.5.1). So nothing of ours is left for the bootloader to trip over.
- After a GPIO1 reset the clock stays, so it must never be one the voltage
  can't carry. Ours is 208 MHz by the PLL whenever the voltage is low, so a
  stray turbo bit changes nothing.
- Reading the bootloader from the flash is therefore not needed for this.

**Docked:** the USB link's keep-alives are transfers, so the first version
keeps the full voltage while the cable is in. The saving is for the Axim off
the dock, which is where the battery counts.

**Built, off by default** (`RP_LOW_VOLTS`, 2026-12-25; not yet run on the
X51v): `hal/x51v/src/lowvolt.rs` (how), `shell/today/src/image/lowvolts.rs`
(when: 2 s after the last thing that needed more). Six PC tests stop at any
moment the clock is too fast for the pins. `RP_LOW_VOLTS=2` is the test
run's build: 1,000 ways down and up at the first standby, timed, the RAM
summed after each. `cargo xtask emu-volts` asks for a faster clock, crashes,
hangs, and keeps the pins from coming up, each while low; then it leaves the
real standby clock by a button, by the dock and by an alarm. The image
records every write of the pins and the clock in order, and the check fails
if a faster clock is written before its voltage is up and settled, or if the
alarm sounds before it.

**First run, 2026-12-26: failed, and rightly.** The voltage never went down
in 20 s of the clock: held up by the card at all 564 looks. Read in the code:
the main loop never closed the card or the sound after using them, though
app-processes.md says each pass does, so one touch held the voltage up for
good. Now the loop closes them before it asks to go down, and the 2 s of quiet
count from there. The runs were also numbered 31 to 36, past the 30 s the
loader takes as a limit, so each would have been the plain run: now 21 to 27,
and a refused limit fails the check.

**The sound's ring (the coordinator's review, the same day):** a ring plays on
by DMA with no thread touching anything. A paused song's ring is stopped in
the loop's next pass (`music_speaker_in`), so nothing was found that plays on
past 2 s; the chip alone stays awake for its 5 s. The rule asks all the same:
the voltage stays up while the DMA channel of the SD card, the CF card or the
sound moves data. A screen recording holds it too (`main.rs`, at
`lowvolts::step`): it writes the card only as something changes
(`recorder.rs`, `rec_with_dyn`), so under a still clock it can go past 2 s
without a touch. Nothing in Today reads the microphone yet; a voice recorder
needs its own line there. Run 27 leaves the sound's channel running by itself. The
line at each way up says how long the voltage was low, and the check fails
under a second of it.

**Second run, 2026-12-26: failed too, for a second reason.** The sound's part
held (low in 0 of 269 looks), the card's never let go in 49 s. Until the first
switch the shell counted as thread 0, though its number is 1: the card it had
open then stayed marked against 0, which never comes back. The kernel now
names it as it makes it a thread. **Not yet run again.**

**A gap it leaves, not new:** started from Windows Mobile at 208 MHz and the
low voltage, the OS finds both and leaves them. It then says so in the log and
never lowers anything. What a game does from there is a check of its own.

**Still to be measured, by the test run, before any kit:** the PLL change's
time each way; the voltage's way up a thousand times over; the RAM checked
after each; card reads and a joined Wi-Fi while low; a touch to its first
frame.

## What keeps the loop awake (2026-12-26)

Counted by `cargo xtask emu-wakes`, so the emulator's numbers, not the X51v's:
about 1,000 loop wakes a second on a still Today and under the standby clock.
The first cause named (the pen thread's 5 ms look) was wrong: it cut about
half a sleep a second short. The loop asked for 1 ms itself.

| Who asks | When | What it really needs |
|---|---|---|
| The dock's ping (`relay_pass`) | The port open and no relay behind it: a ping is given up after 2 s and the next goes out at once, so one is always out. Holds under the standby clock too. Read in the code; the emulator's port is always open | A look every millisecond for 20 ms (a relay that is there answers by then), then the usual look every 50 ms |
| A question to the PC, the radar's picture, a fade, a frame, the radio starting | Only while under way | As it is |
| Rows and an app's backdrop made ahead | Until made; one refused is not asked for again | As it is |
| The living sky | Its next step, about 30 a second on Today. **Wrong here until 2026-12-26: "not under the clock".** It asked there every millisecond, and on the PIN page and under the app switcher 30 times a second (below) | Nothing while it isn't seen |
| Nothing | Always | 50 ms: a missed pen interrupt, an alarm, a card and the dock are found by it |

**Counted again (`emu-wakes` at `e8e1fddac`, the emulator, loop wakes a second
before and after):** docked with no relay 993 and 33; off the dock 206 and 24;
the standby clock 207 and 24. So off the dock the cause *is* the pen thread's
5 ms look, which the ping had hidden, and it fits the ~217 a second inferred
from kit 20's log on the X51v. Worth about 2 mA by estimate. The check still
fails: 10 sleeps a second end early for a cause not named, and a press was
seen 8 ms later than before, not explained.

**The ten named (2026-12-27).** The sound's thread and the storage worker each
looked every 200 ms whether or not they had work: five a second each, and the
only wakes left between the loop's own four. A still screen was cut to 100 ms
sleeps by them. While the loop sleeps its seldom look out (nothing plays,
runs or is asked) both now wait with no timer; the loop wakes the sound's
thread as it wakes itself, before it can start a song or a chime. The run
before the fix, counted in the emulator: 9 to 10 loop wakes a second with the
screen on and still, docked 33 to 43; every one of 12 presses read at once.
Expected after it: 4. What it saves on the X51v isn't measured.

**The third one (2026-12-28).** With those two at rest `emu-wakes` still failed
its 80 percent rule by a hair (9,996 of 12,500 ms, 5 wakes a second): the film's
thread looked every 200 ms with no film open. It now waits with no timer, and
the loop's pass wakes it when it finds a film open. Counted after it in the
emulator, a pass: 4 wakes a second on a still screen and with the light off, no
sleep of either cut short, 12 of 12 presses seen by their interrupt. Not
measured on the X51v.

**Off the dock no question is ever out, so the ping's fix saves nothing
there.** Every build now logs, with each battery reading, the loop's
wakes a second and the three that asked most
(`power: N loop wakes a second in ...`). On battery that line in the next
X51v log settles whether anything else asks.

## The hidden sky (R1192, 2026-12-26)

**Measured on the X51v** (kit 21, `1f97d9aec`, docked, rain in the forecast):
behind the standby clock 304 to 307 loop wakes a second, 285 of them asked by
the sky. Its step is never taken there, so it stayed due, 1 ms at a time.
`emu-wakes` had no forecast on its card and so no sky at all: it counted 20.

**The 94 mA does not include it.** That sum comes from a bare test program,
with no shell and no sky. The wakes come on top of it in the real OS:

| Behind the clock with a moving sky | mA | Known by |
|---|---|---|
| The processor awake at most 69% of the time: 306 rounds a second, 3.27 ms each, 1 ms of it asleep | up to ~41 at today's voltage, ~23 at Dell's for 208 MHz | **Estimate:** the 181 mA of busy against asleep at 624 MHz (measured), taken down with the clock and the square of the voltage |
| The graphics memory kept awake: it sleeps only in waits of 50 ms and more | 25 | Measured in the test program; that it stays awake is read in the code |

| The light and its driver off, as in Windows Mobile's 50 | mA, estimated |
|---|---|
| Kits 20 and 21: turbo off, full voltage, the sky asking | up to ~202 (161 + 41) |
| Kit 22's voltage and graphics sleep, the sky still asking | up to ~142 (119 + 23; the graphics memory awake) |
| The same, the sky held | **~96** (94 + ~2 for 20 looks a second) |
| Windows Mobile | 50, one reading |

The clock's own light, 5%, comes on top in all of ours: 24 for its driver
(measured) and about 8 for the light (estimate from 120 at 80%).

**The class: a step asked for that nobody takes, or nobody sees.**
`shell/core/src/covered.rs` puts everything that comes up over Today on top
of a rainy one and compares the draw lists for a second: a wake must change
something seen. On kit 21's code:

| Over Today | Wakes a second | Seen |
|---|---|---|
| The standby clock, also with the battery empty or the PIN page under it | 1,000 | 0 |
| The PIN page: the sky's step taken and a frame asked for, though Today isn't drawn there | 31 | 0 |
| The app switcher: its solid stage lies over the whole weather card, the sky stepping under it as it did under the carousel (K9) | 32 | 0 |

Not hidden, so left as they are: the shade and the Start menu leave part of the
card in view. An alert, Weather and its settings are screens of their own, and
the sky never asks there.

Also found there: a movement caught by the clock would ask for ever.
`Shell::animating` now says no under it, since no step is taken. The idle time
makes that unlikely in use; it was not seen on the X51v.

**Coming back** (PC tests): the first frame that shows any of the card
has the rain in it, from the clock, the PIN page, the switcher and an app
opened from it, and so has the picture of Today drawn ahead behind an app. A
page still arriving as the clock comes is put in its place, so it is never
shown part of the way after the waking touch; the switcher's cards go on from
where they were and are there within a step. The clock and the light go by the
time since the last touch, never by whether something moves.

**Next, not of this class:** on Today with the sky seen, the same log has
about 225 wakes a second asked by a frame for 30 steps, so 7 or 8 a step.
Two would do: the step, and the graphics chip's line as it ends.

## Better than Dell's (rule 0)

50 mA is the floor to beat, not the target.

| Dell's | Ours |
|---|---|
| Guesses from load: a second of quiet for each step down, looking four times a second for ever | The shell knows it is still: straight down at once, and no looking |
| Graphics memory sleeps after 10 s | Sleeps with the loop, 50 ms after the last change (built, off by default) |
| Infrared left on; 2700G cores left running | Off when unused |
| The light off is as low as it goes awake | **The processor in standby with the clock face still up** (`PWRMODE` 2, written, never run here; Dell never uses it). The picture is in the 2700G's own memory, so nothing needs the processor between two minutes |

The last is the big one, and the least known. The light must be off, since
the processor drives its brightness; whether a touch can wake it from there
(GPIO94) needs Intel's manual; and nothing has shown this board coming back
from standby. It is measured attended, on its own yes.

**Order:** the voltage on the standby screen; the graphics memory's sleep;
the same two for any still screen with the light on; 104 MHz; standby.

**Its registers beside ours, both at 104 MHz with the light off** (Windows
Mobile's `backlight-off`, our state 9; both logs of 2026-12-27). What differs,
the only candidates readable:

| Register | Windows Mobile | Ours | |
|---|---|---|---|
| `CKEN` | `00D91AA2` | `01D95F63` | ours keeps seven more clocks on: bits 0, 6, 7, 8, 10, 14, 24. Five of the kind were worth 2 mA |
| `MDREFR` | `0014E018` | `2014E018` | bit 29 |
| `MSC0`, `MSC1` | `12821898`, `7DF47FF1` | `128238D8`, `24842481` | ours put the bus back for the reading |
| Pins' direction, 0 to 31 | `F3FB861C` | `D3FB861C` | GPIO29, the sound's data in: his is an output, ours floats if nothing holds it |
| Pins' levels, 0 to 31 | `05344BE6` | `81344BE6` | GPIO26 (likely the touch chip's data) low, GPIO31 (the sound's frame) high in ours |
| Pins' levels, 64 to 95 | `50F1C000` | `52F1C000` | GPIO89 high in ours: the Wi-Fi chip's reset held with its supply off |
| Pins' levels, 96 to 118 | `01E9EFC0` | `0181EFC1` | GPIO96 (a headset's microphone) high; 115, 117, 118 low in ours (the panel's own maybe, off in state 9) |
| 2700G `COREPLL` | `BB1`, 99.67 MHz | 149.50 MHz | never measured |

**The two to settle first, read in Dell's code (2026-12-28):**

| Line | Dell, the chip off | Ours, the chip off |
|---|---|---|
| Sound's I2S lines (GPIO28, 29, 30, 31, 113) | all five plain outputs held **low** (`wavedev.dll` `0x02464458`, state 4, called on its power-down `0x024649C4`) | left with the I2S controller: 28 and 31 read high in some states and low in others (28 in state 3, 31 in 2 and 9), 29 an input with nobody driving it. Only GPIO117 and 118 are held low (`pins_down`) |
| The Wi-Fi chip's reset (GPIO89) | left as it was running, **low** (cpld.md "Wi-Fi power-down"; low in every Windows Mobile dump looked at) | held **high** into a chip with no supply (AxDroid's order, `POWER_DOWN`) |

A line held high into a chip without its supply can feed it through its own
inputs, all the time. **Suspected: neither is measured.** Proposed: both as
Dell's, but done by the driver's own power-down in both cases, and at the start
too, since a radio never turned on since the reset is held high as well. Written
first for the measuring run, one state each, so each has its own figure. It
moves pins on the X51v, so it waits for the owner's yes by name.

**The seven clocks:** a few mA at most (five of the kind measured 2), so they
come after the two above and the 2700G's PLL.

**Measured again 2026-12-28** (`docs/reports/runs/2026-12-28-draws3.md`), every
part on its own: screen off 30 against 30, light off 55 against 48, the home
screen 217 against 196. With the light off a white picture is worth 13, the two
chips' lines 2 at most. The clocks' and the cores' states followed the white one
with the panel still white in the first and just back in the second: no figure. Next: those with the picture
put back first, all together, and `PLLSTAT` read while the 2700G's PLL is off.

**Measured 2026-12-28** (`docs/reports/runs/2026-12-28-draws2.md`): 104 MHz on
the lit home screen saves 30 mA (264 to 234, his 196). Light off 78 (48). Screen
off with these lines low 39 (30), at most 10 less than without them; no gain
seen from them with the panel on. Still open from it, in this order:

(After the second run; both answered.) The card was held by the search for
films, one folder a wake; it now goes on until done. The memory on the 2700G's
chip did wake: only its status lagged (docs/hw/2700g.md).

**Measured 2026-12-28, the fourth run** (`docs/reports/runs/2026-12-28-draws7.md`):
every part together, white against white: lit 197 (196), light off 47 (47 to 48),
screen off 28 (30). Level, no win: the room was cooler and the base itself read 6
lower than in the third run. The 2700G's PLL does stop (`PLLSTAT` bit 2 clear).
A dark picture costs 12 with the light off and 15 lit. Next: Windows Mobile and
ours in one visit. Windows Mobile: `rp-wmstates`, six steps, its light set to
the most (137 of 216) by itself and put back, white and black. Ours:
`RP_DRAW_SHORT` with the measuring build's switches, the same five pictures
with every part on. What raises the clock at rest: each line of the log is a
card write, and a write holds the voltage up 2 s; `RP_LOG_GATHER` keeps the
lines together while it is low.

**From level to ahead: what is left in the figures** (draws7, by subtraction;
the expected gains are estimates, not measured):

| Piece | In | mA | What could take it down | Expected |
|---|---|---|---|---|
| The light at 137 of 216 | lit | 150 (197 less 47) | the same light for less: how its supply behaves at other PWM frequencies has never been read on this unit. A dimmer light is no win, it is another state | not known |
| The panel up, white | lit, light off | 18 (47 less 29) | fewer pictures a second while nothing moves | 1 |
| A dark picture on top | the home screen, the clock page | 12 light off, 15 lit | lighter colors on battery, the owner's look to pick; the same slower refresh | up to 12 and 15, only with a white picture |
| The clock and voltage up for the card's log | real use at rest, not the settled figures above | about 4 as a mean: up 28 s of 287, some 40 more while up | `RP_LOG_GATHER` | most of the 4; the run's own lines are part of it, so less in daily use |
| Everything else, the screen off | all | 28 | processor standby (its share of the 28 is not known); the RAM's refresh by its temperature, never looked at here | not known |

**Why the refresh is worth only 1, and what may be worth more (2026-12-28, the
panel's data sheet LCP-04006A, pages 10 to 13; nothing run).** The panel is
rated for 55 to 61.3 pictures a second in its full resolution, so 60 can fall to
55 and no further inside the rating. Its own supplies take 44 mW as a rule and
95 at most, 12 to 30 mA at the battery with the converters' loss: the 18 and the
30 measured for a white and a dark picture lie in it. Of that, 27 and 55 mW are
the 5 V its gray levels' amplifiers run on. **The 8-color mode needs no gray
levels, so 8 to 17 mA is the most it can take off, and likely less:** the data
sheet gives no figure for it. The search is two words and a meter reading beside
each (`RP_EIGHT_COLORS`, R136, ADR-0031), on the owner's yes. First run
on the X51v (2026-12-28 09:30): both words sent, the panel off and on after
each, the run whole; whether the picture changed was not seen, and the meter
read one part of four, so it says nothing of the mode or its saving. Two
more the same morning, the meter read every 2 s: 615 mA before and 595 after
"all low", 610 and 620 around "all high", with a headset being called in some
parts and not in others; then the two words in turn, twelve times ten seconds:
**656 against 652 mA and the same picture under both (filmed). Register 5 does
not reach the mode.** What is left: whether `CO` is tied on the board, register
0's half resolution with timing of its own, and a darker picture, which is
already measured. The half
resolution runs its lines at half the rate and would need new timing in the
2700G with it: a thing for later, if the first is found.

So at the same picture and light, only the refresh has a figure behind it, and
it is 1: a clear lead lit has to come from the light's supply or the dark
picture. The light is read first, docked runs can't show it. In daily use the
lead is larger already where Windows Mobile keeps its light on and ours goes to
the clock page, but that is a different state and never counted as the win.

**That run as it was built, 2026-12-28** (`RP_DRAW_RUN` of 00a184eac,
`rp-draws7`, SHA-256 `8be1d83196830fd5…`; no earlier image is to be loaded;
eleven states, about 9 minutes; needs the owner and his yes by name): the lines
low; the three clocks alone; the cores alone; every part; the panel off; the lit
home screen with every part; the base again; the dark white picture; the lit
white one; the panel off again; last, the memory on the 2700G's chip asleep too.
That memory is last because it was worth 2 mA at most and its waking is the
least proven part. `PLLSTAT` is read while the 2700G's PLL is off. Docked and
alone first: the same order with nothing switched that needs him
(`RP_DRAW_DRY`, ADR-0031).

**In the emulator (2026-12-28, `emu-draws` on 00a184eac, a pass):** all eleven states in order, each
with its own savings on, the panel down and up again, the dark picture back after
each white one. Not shown there: the memory on the 2700G's chip asleep (its
status is not modelled as the chip's, and the X51v showed it in the
third run) and whether the 2700G's PLL stops (its `PLLSTAT` is a fixed answer).

**The lit screen's 21 mA, a guess to test:** the panel draws more for a black
picture than for a white one (13 mA with the light off), and our home screen is
mostly dark. State 9 against state 6 answers it, and state 6 less state 4 is
what the light itself costs (Windows Mobile: 196 less 48). Dell's lit picture
was not logged, so the two systems' pictures are not known to be alike.

**Windows Mobile was measured with a white screen (found 2026-12-28, read in
our own two programs):** `rp-wmstates` (its 47, 48 and 30) and `rp-wmwake` (its
196) each lay a white window over all but the top bar. Ours were read on a dark
clock face and a dark home screen. So the pairs above are not one state:

| | Ours | Windows Mobile | Behind by |
|---|---|---|---|
| Light off, both white (measured) | 55 | 48 | 7 |
| Lit, ours dark, his white (measured) | 217 | 196 | 21 |
| Lit, both white (**worked out:** 217 less the 13 seen with the light off) | about 204 | 196 | about 8 |

If that holds, the lit screen has no gap of its own: the light costs about the
same in both, and the same 7 or 8 is missing lit and dark. It would then be in
what runs behind the picture (three clocks, the 2700G's cores, its PLL), which
states 8 and 9 of the next run read on white, all together. This excuses
nothing: a dark picture is what our OS shows, so its cost is ours to beat too.
What Windows Mobile draws on a dark picture is not known (R1432).

**The panel's rate:** ours runs at 60.26 Hz, Dell's at 56.37 (docs/hw/2700g.md,
P17). What the panel spends on a picture should go with its rate, so a still
screen at 58.31 Hz, inside the panel's rating, may save about 1 mA (**estimate,**
3 percent of the 28 the supplies are worth). Not built.

**None of its figures can be had in the dock:** the gauge reads the battery's
current, and there the dock feeds the device. In the dock a run can only show
that the order holds and every part comes back.

## What a yes for daily use of the low voltages needs (written 2026-12-27)

No kit has them. The yes so far was for one run, the owner there.

| | 208 MHz at 1,163 mV | 104 MHz at 1,050 mV |
|---|---|---|
| Run in the whole OS on the X51v | about 80 s, one evening | about 100 s, the same evening |
| Errors seen | none | none |
| Heat then | 38 C at the battery, 36 at the touch chip | the same |
| Cold, a hot day, a low battery | never | never |
| Other X51v units | one unit only | one unit only |
| Where the voltage comes from | Dell's own table for that speed | the same; Windows Mobile rests there |

- **The margin is Dell's, not ours:** each point is the pair every X51v runs in
  Windows Mobile. The voltages are his labels; the rail has never been measured.
- **What is ours and new** is when it changes and what else runs meanwhile: the
  2700G at 149.50 MHz, our memory timing, the card and the sound raising it.
- **A failure would look like** a freeze or a restart by itself as the clock
  comes up or goes away, or, worse, a wrong byte written to the card without a
  word. So the test has to read back what it writes, not only stay up.
- **Before the question is put:** the emulator's checks (`emu-volts` whole,
  `emu-power`), then a run of an hour at each point with a memory pattern and a
  card file checked every minute, and 100 changes up and down with a touch
  after each. Then one warm run and one below 20% battery.

## The next visit, one plan (written 2026-12-27; needs the owner)

1. ~~Windows Mobile's own screen-off level.~~ Done 2026-12-27: 30 mA.
2. **Done 2026-12-28.** RetroPane, about 6 minutes: `RP_DRAW_RUN` with eight states:
   light off at 104 MHz as state 6 was, then the sound's lines low, then the
   Wi-Fi reset low, the home screen at 208 and at 104 MHz, the first again, the
   panel off, and the memory on the chip with its wake made right. PC tests and
   the build only; no emulator run of this order. It needs a yes by name.
3. RetroPane, an hour at each low point as above, if he says yes to it.
