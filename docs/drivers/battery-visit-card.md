# The battery visit: ours and Windows Mobile's, one after the other

R659, R679, R1435's still page, R1493, R1495, R136. About 30 minutes, out of the dock for most of it.
**Not to be loaded** until each build below has passed its check on the PC (the last column) and the
owner has said "ready".

**Built and passed on the PC, 2026-12-31** (all from 9a86e464a, which holds both mends of that night: the
screen left dark by a run that ended with it off, R1498, and the graphics chip awake with a song, R1497):
step 2 `emu-draws radios` (sha256 `8a25eb94091744b7`), step 3 `short` (`67fa63cfd1147140`), step 4 `sky` (`4d8fdb8097b894ec`). The files are
in `target/visit/` of this branch's checkout.

## Not in it (first, so nobody looks for it)

- **Real sleep.** It needs its own yes, and the power button tried first.
- **Windows Mobile's Wi-Fi current.** It can't join a network with a password; its figures stay those of 2026-12-09.
- **The light that follows the picture** (R1489): built, off, waits for a look by eye.
- **A kit.** These are test builds; the clock is the only new thing to look at.

## Can anything go wrong?

- Voltage and clock: only the ones already approved (208 and 104 MHz at Dell's own voltages, light off or a still page), and step 4's new use of them, which has no yes yet.
- A hang ends in a reset at the card's own loader; Claude then sends the safe loader before anything else.
- The CF card is never written. The SD card gets the run's logs.
- It stops by itself if the battery is low, and at the dock.

## The steps

| | What | The owner does | Time | What it settles | Check |
|---|---|---|---|---|---|
| 1 | **The clock, by eye** (the everyday build) | Lifts it out, leaves it alone until the clock comes, looks: white and whole, no colored dots at the edges. Waits for one new minute (it moves a little). Touches it: Today comes back in the right colors | 3 min | The 8 colors and the small moves on the real screen (R1495) | `emu-still alarm`, `emu-clocksoak` |
| 2 | **What the radios take** (`RP_DRAW_RADIOS`) | Before it: Wi-Fi joined once, so it knows the network. Then lifts it out when the light says so, and leaves it alone | 6 min | Wi-Fi joined and unused; Bluetooth on, with and without its sleep | `emu-draws radios` |
| 3 | **Every saving together** (`RP_DRAW_SHORT`) | Lifts it out when the light says so, leaves it alone | 6 min | Lit, light off and screen off, black and white. The part with the light following the picture gives none up on a bright wallpaper, and its line says so (R1489) | `emu-draws short` |
| 4 | **What the moving sky takes** (`RP_DRAW_SKY`), **only on the owner's own yes to it:** the lower voltage he approved for a still page, here used 30 times a second between the sky's steps | Lifts it out when the light says so, leaves it alone, and says whether the sky stuttered in the third part | 4 min | The 50 seconds after each touch, today's most costly (R1435) | `emu-draws sky` |
| 5 | **Windows Mobile the same way** (`rp-wmstates`) | Wi-Fi and Bluetooth off, out of the dock with no cable at all, opens it, leaves it alone until it says DONE | 4 min | The same pictures, the same battery, the same air: the only thing that makes 3 a win or not | ran 2026-12-27 |

Claude restarts it into Windows Mobile for step 5. After it, one tap by the owner: the loader.

## What each result would mean

- **3 beside 5:** closer than 5 mA is level, not a win. Last time: 197 to 196 lit, 47 to 47 light off, 29 to 30 screen off, on different days.
- **2:** Wi-Fi joined and idle was 588 to 599 in an old bare program against Windows Mobile's 341 to 350, screen on. The whole
  OS with the radio's power save has never been read.
