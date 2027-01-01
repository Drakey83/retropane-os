# The hands-off drivers' run on the X51v

R1344, R1355, R740. Built with `RP_DRIVERTEST_ALONE=1 RP_CF_READ_ONLY=1` from
`claude/drivers-battery-power-14a617`. **Not to be loaded** until this very build has passed
`emu-drivertest` and the owner has said yes to it.

## Not in it (first, so nobody looks for it)

- **The battery's figures:** docked, the meter doesn't read what the Axim draws. They need it out of
  the dock, beside Windows Mobile the same day ([ROADMAP](../ROADMAP.md) items 1 to 6).
- **Sleep and the standby button**, and any voltage or clock change: the savings are off in this build.
- **Pen, buttons, hold switch and dock parts:** they need a hand.
- **Dell's side.** Ours alone is measured here; a figure counts as a win only beside Dell's from the same test.
- **How anything looks.**
- **The sound mixer's own time and films:** the mixer has its figure of 2026-12-28; both left out, the
  build is small enough to leave Game Mode its room.

## What it writes

| Where | What |
|---|---|
| The SD card (the spare PNY, 32 GB) | three files of its own, `rp-group-r.tmp`, `rp-group-a.tmp`, `rp-group-b.tmp`, removed after; the run's log; the test in Calculator's place for the run, put back after |
| The CF card | **nothing**: the card's driver refuses every write in this build, and its write round is left out |
| The built-in flash | nothing |

## What it measures

Reading and writing ordinary files on the SD card, by DMA as the OS now writes; reading the CF card;
2D and 3D; sound gaps under load; the light's steps; Wi-Fi's join and sending; Bluetooth off and on.

## Before it

1. The loader that can't write the CF card, in RAM; then the drive read only.
2. The Axim in the dock, on its power, the PNY card in.
3. The sound at 5%.

It stops at 48 C. A hang ends in a reset at the card's own loader; the first step is then done again
before anything else is sent.
