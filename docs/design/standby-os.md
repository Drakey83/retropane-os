# Standby in the OS, whenever the screen is off (R659, R372, R136; ADR-0031 D3)

**Status, 2026-12-28: a plan. Standby itself ran on the X51v that day, four of
four ended by their alarm on the second, from the test image `rp-power`
([the run](../reports/runs/2026-12-28-standby-2.md)). Not in the OS, not in a
kit. What it draws is not measured, nor is a wake by the power button.**

- **Dell's:** `PWRMODE` 1, 3 and 7 alone (idle, sleep, deep sleep). His screen
  off is an idle processor; his suspend wakes through the bootloader, 498 ms
  from the alarm to lit (`rp-wmwake`, 2026-12-26).
- **Ours:** between the two. The memory and the core are kept, so the OS goes on
  at the next instruction, and it can be used for rests of seconds where his
  suspend is only for minutes.
- **Two figures decide it,** both to be measured the same way (below): ours in
  standby, and his asleep. His 29 mA with the screen off is awake, so it is not
  the figure to beat.

## When

Only when all of these hold, asked again just before the way down:

| Asked | Why |
|---|---|
| screen off, its light and supplies down | the 2700G's picture stops with it; a panel left up fades to lines (seen 2026-12-28) |
| the next thing due is 3 s away or more | the alarm counts whole seconds, and is written a second ahead |
| no sound, no film, no DMA running | their clocks stop |
| no card command open, the log on the card | the same; the slots stay powered |
| Wi-Fi off, Bluetooth off (first version) | whether either can wake it is not known |
| out of the dock, no PC on the cable (first version) | the USB port's clock stops: the PC would see it go |
| no port or game running | Game Mode owns the machine |
| the savings' switch and its own switch on | one way to turn all of it off |

Music with the screen off therefore stays on the savings that kit 23 has.

## Down and up

1. The savings' own way down: 208 MHz, then 1,163 mV (`lowstandby::trip`).
2. The alarm: the earliest of the next deadline, the next appointment and an
   hour. What the owner's own alarm needs is kept, and put back at the wake.
3. Standby.
4. **The timer first of all.** `OSCR0` begins again from 0. Written forward to
   what it would have been, every deadline, animation, timeout and the hardware
   watchdog's match stay right with no change of theirs; `sleep.rs` puts the
   same register back already. The seconds come from the clock, and the part of
   a second from the tick waited for on the way in. After a wake by a button the
   part is not known: it is taken as the least, so no deadline comes early, at
   most a second late.
5. Why it woke. Only a deadline, nobody there: its work is done dark, and it
   rests again. A button, the dock or an alert: the voltage, the clock, the
   screen.

**A match that was jumped over is the trap.** The timer interrupts when its
count equals a match, so one that fell due inside the jump would come only when
the count goes round, 22 minutes later. So, tests before any code:

| Case | Must |
|---|---|
| a match due while asleep (each of channels 0 to 3) | be fired at once at the wake, once |
| a match still ahead | stay as it is, and fire on its time |
| a match one tick, or a few, after the new count | not be missed: written again after the count, then compared |
| the watchdog's match (channel 3) | be fed first: put a whole period ahead before the count is written, so it can never lie just in front of it |
| the count going round during the rest | all of the above |
| channel 4, on its own counter | its own count and match, by the same rules |

Linux's order puts each driver's clock back by itself; one register does it
here for all of them.

## Wakes

| By | How | Known |
|---|---|---|
| an alarm, an appointment | `PWER` bit 31 | shown on the X51v |
| the power button | GPIO0, both edges | not shown |
| the dock's power | GPIO11, to be added | not shown; Dell wakes on it asleep |
| the other buttons | asked for only if the screen-off state answers them today | to look up |
| a card put in | noticed at the next wake, as asleep | a choice |
| Wi-Fi, Bluetooth | not in the first version | not known |

## In this order

1. The button's wake (`RP_POWER_STANDBY_BUTTON`), watched. Only once it passed,
   the figure (`RP_POWER_STANDBY_DRAW`), the first hour with nobody watching, and
   Windows Mobile's own asleep (`rp-wmasleep`), a charge between the two.
2. **If ours isn't well below the 28 to 29 mA of our screen off, none of the
   rest is built,** and the full sleep (sleep.md) is taken up instead.
3. The timer's write and the wake's reason, with PC tests: a deadline, an
   alarm, the watchdog's match, the count's wrap at 22 minutes.
4. Joined behind its own switch, off. The emulator idles where the X51v stands
   by, so it can prove the order and the timer's write, not the standby.
5. One watched run on the X51v, then the switch on.

**Not for kit 23** (Claude's call, the owner's delegation 2026-11-30): the kit
takes the savings already measured; this has steps 1 to 5 to go.

## How the draw is measured

No chip here counts charge and nothing reads the current in standby.

- **The line's own memory:** how fast the current's line follows is measured,
  then read first thing after each wake. Works only if the line is slow enough.
- **The voltage:** two marks at one load, an hour of standby in six parts, two
  marks more. The charge between marks A and B, and C and D, is counted from the
  current, which gives the mV a mAh is worth on this pack; what the voltage fell
  beyond that is the hour's. Expected error: about 1 mA (worked out from a mV
  of noise a mark, not measured). If A to B and C to D disagree by more than a
  tenth, the figure is given with that as its error.
- **Voltage against charge is no straight line** and moves with the pack's heat
  and its rest. So both sides start at the same level, after the same rest in the
  dock, within a few degrees; each mark logs all of voltage, current and the
  thermistor, and its voltage in parts, whose scatter is the error given.
- **Closer together than that error is "level", not a win.**
- **Windows Mobile's** by `rp-wmasleep`, the same marks and the same six sleeps
  of ten minutes, on the same pack from the same charge. Its load is the lit
  screen, ours the bare test's: each side's own slope is used, so it doesn't
  matter. Its wakes light the screen for a few seconds; the log has how long.
