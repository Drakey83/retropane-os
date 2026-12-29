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

## The visit that measures the whole OS (`RP_DRAW_RUN`, written 2026-12-26)

One build, off in every kit (`shell/today/src/draws.rs` the order,
`image/draws.rs` the switches). The states with the light off stand under the
standby clock, 3 and 4 on the page that was up. Each settles 15 s and is read
for 24 s, every 2 s, with nothing written to the card meanwhile. **Not run yet, neither in the emulator nor on
the X51v.**

| # | State | Answers |
|---|---|---|
| 1 | light off, the USB cable in, the dock's power out | what our own cable costs |
| 2 | light off, out of the dock | against Windows Mobile's 47 |
| 3 | light at 137 of 216 | against its 196 |
| 4 | light at 103 of 216 | against its 153 |
| 5 | light off, Dell's voltage for 208 MHz | that saving alone |
| 6 | light off, the 2700G's memory asleep | that one alone |
| 7 | light off, the board's USB power off | never measured |
| 8 | all three | whether they add up |
| 9 | as 2 | whether anything drifted |

Beside each figure the log says how many readings found the pins at `100` and
the clock at 208 MHz, and how long the 2700G slept: a saving that never came on
is `BAD`, not a zero.

**How it begins and ends.** `draws::start(with_low_volts, now_ms)`, called by the
group test's program; `draws::over()` says it is done. `with_low_volts` is false
unless the decision was yes to the lower core voltage by name: then 5 is passed
by, 8 has the other two only and says so, and nothing in the build lowers the
voltage at any time, also not under a standby clock that comes up elsewhere.
`over` always comes: after the last state, at the dock's power, at 3,550 mV, or
after 3 minutes' wait for the power or the cable; 12 minutes at the very most. A
state that failed is `BAD` in the log and the run goes on.

**After a crash.** The OS's crash path raises the voltage and wakes the 2700G's
memory (`clock_put_back`); the loader's start puts the light's driver, the
light and `0x1C` bit 3 back as they were at its first start (`board.rs`). Read
in the code, not tried with this run.

**Board bits it writes:** `0x1C` bit 3 (off with the cable in on this X51v on
2026-10-11, no harm; udc.md) and the light's driver. **No 104 MHz:** that needs
its own yes. **The SD card's power is not in it:** the OS has files open on it;
it belongs in the bare test program (`rp-power`), not written yet.

**The steps** (about 7 minutes, the hands twice; Wi-Fi and Bluetooth off first):

1. The Axim in the dock. Pull the dock's POWER cable out; leave the
   USB cable. The screen goes dark.
2. Under a minute later the light comes full on: lift the Axim out of the
   dock and lay it down. Don't touch the screen.
3. It goes dark and lights up by itself, on and off. After about 6 minutes the
   light is back to the setting and stays: put it in the dock, the power cable
   in.

## Where the other ~46 mA can be

Ranked; none is proven.

1. **104 MHz at a lower voltage again.** Dell's speed control steps down one
   speed after four samples of 250 ms with the processor mostly idle, as far
   as 104 MHz (1,050 mV by the label) when no radio or serial port is in use
   and the LED driver isn't at work (`battdrvr` `0x23de5cc`, code). The light
   plays no part in it. **Settled 2026-12-26: it is where Windows Mobile
   rests**, 104 MHz with the code `000` in 25 of 30 readings at its 47 mA.
   Our own 104 MHz point once drew ~30 mA less than turbo off, at the full
   voltage (`power-0002`, x 2.13), where 208 by the PLL gives 5. So perhaps
   10 to 25 mA (estimate). Ours at `000` is still to be measured; it needs
   approval, since the yes so far covers only 208 MHz at its own voltage.
2. **The board's USB power** (CPLD `0x1C` bit 3): on in ours, off in Windows
   Mobile with no cable. Not measured; in the next normal run. It was off in the 47 mA
   run (`0x1C` read 0004).
3. **The SD card and its slot:** never turned off in our runs (the log is on
   it). Not measured. A card's own idle draw differs from card to card.
4. ~~The 50 itself.~~ Measured again 2026-12-26: 47, held for 16 readings.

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
