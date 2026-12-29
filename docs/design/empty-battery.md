# What an empty battery needs (R707, R740, ADR-0031)

**2026-12-26. The first row of the proposal is built for kit 22 (ADR-0031 "A
battery running out") and has not run on the X51v; nor has the sleep it ends
in.** The words' light is written for kit 22 and has not been compiled or run
(2026-12-26). The ruling on what may ring at 0% is below.

## What happens in kit 21 and before

Read in the code (`image/power.rs`, `Shell::set_battery`):

- 10%: "Battery low: dock it", once. Wi-Fi goes off on a low battery.
- 0% (3,519 mV corrected for the load, one reading a minute): the log is
  written to the card and the clock face comes up with "Battery empty: dock to
  charge", its light off. A touch wakes it as usual.
- Nothing else stops. No code was found that ends a song, turns Bluetooth off
  or saves other unsaved changes for it, and the device never sleeps.

At rest with the light and its driver off it still drew 142-167 mA
(`power-0001`). What is left under 0% is not measured. If it is 1-2% of a new
1,100 mAh pack (an assumption), that is 4-9 minutes, less in the worn pack.
Then the power goes wherever things stand: the memory is lost, and the cell
is run down to its own cut-off (~2.5 V), which ages it.

## Findings, not answers

Dell's driver warns below 25% and 14%, forces 0% under 3,450 mV corrected and
hands over to a "battery empty" notice (battery.md). The memory outlives a
pack change on a small backup cell. What Windows Mobile does after that
notice, and at what voltage it sleeps, has not been traced.

## What the cell and the user need

1. Nothing half written, ever.
2. The words readable: a light that is off cannot tell anyone to dock it.
3. The draw down at once, so the memory outlasts the walk to the dock.
4. A last stop well above the cell's own cut-off.
5. Docked again: back where it was, not a cold start.

## Proposal

| When | What | Needs |
|---|---|---|
| From 10%, or 3,500 mV under load | Changes and the log on the card at once; a recording ended and saved at 5% or that voltage | Built |
| 0% on two readings 5 s apart, off the dock | The song held, Bluetooth and Wi-Fi off; the dock brings them back | Built |
| The next 10 s | The words with the light on low, then dark. A touch or button in the dark shows them 5 s more; one in their light opens the OS for a minute at most, in case the gauge is early. Over an open app the same (the clock comes over it since 2026-12-26) | Written; testing showed the picture and its times on 2026-12-26 (relayed by the tracking session, which counts it as the yes) |
| Then, until sleep is proven | The standby clock's low state: 208 MHz at Dell's voltage and the 2700G's memory asleep, about 92-94 mA by sum | The voltage's test run |
| Then, once sleep is proven | `rest(Why::Empty)`: asleep, memory kept; the dock's power or the power button wakes it, the clock each hour to look at the pack | The sleep's first run |
| Asleep and still falling, under a second, lower limit | Off (deep sleep): everything is saved already, the next start is a cold one | The sleep's own draw and the voltage's fall, measured |

Better than the original because the saving comes first, while there is still
charge for it, and because the hourly look turns the device off before the
cell's own protection does. Two readings, since one bad one must not stop it.

**What rings at 0% (the ruling, 2026-12-26, relayed; ADR-0031):** alarms and
timers do, plain reminders don't: silent and dark, they show as missed on the
dock. The OS has no countdown timer yet; one must ring as an alarm to come
under this. At most eight missed ones are kept.

**To measure, in runs already planned:** the draw asleep, the minutes from 0%
to the last log line, and the corrected voltage there (the curve, audit C119).

**Order:** the first row by itself; its words and light once the user has
picked; the rest with the voltage run and the sleep's.
