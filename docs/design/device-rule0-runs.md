# The hardware drivers' device runs (R740): two, and a third handed on

Every fact that needs the real X51v, folded into as few runs as possible. **None has been run.**
Since 2026-12-25 run 3 is the battery session's (R24, R372), kept here until its own card replaces
it. Each waits for kit 20 to be through and for the ready. No run writes the built-in flash, a
voltage, a clock past the one found, a charger pin, or an unproven board bit; none formats or deletes
on the card.

## Run 1: the next kit (nothing extra to load)

*For the user, about four minutes, buttons and switches:*

1. Press **power** once: the screen goes dark. Press again: it comes back.
2. Start a song, press **power**: the song goes on in the dark.
3. Slide **hold** on and press any button: it says. Slide it off.
4. With headphones that have a button: one press pauses, two is the next
   song, three is the one before.
5. Set an alarm two minutes ahead and leave the Axim alone: the light blinks
   after it rings, until you touch the screen. **Please take a photo or a
   short video of the light.**
6. With no song playing, pull the SD card out: it says. Put it back: it
   says, with no restart. If it says instead, it took the card for another
   one: please tell me. If it says, restart from Start.

*For the session:* step 6 only once `emu-today-switches` has passed with the card lifted and changed.
Nothing is written to a card that came back until it is known as the one the system started with
(hw/sd.md). No step opens the battery latch: with the pack loose the device may die, so the latch waits
for a day the user swaps the pack anyway. The log must hold `power:`, `hold:`, `SD slot:`, `light:` and
`infrared: off (GPIO81 0 -> 1)`. It answers GPIO52 pressed and at rest, GPIO12 and GPIO27, and the
light's patterns.

## Run 2: the built-in flash looked at (`rp-flashlook`)

*For the user:* nothing to press. It reads the Axim's own storage and writes
nothing to it. Under a minute, then it is back at the loader. The user must
be there, as for anything with this chip.

*For the session:* the program can't write: the driver has no such command
(`drivers/docg3`), and the emulator's chip goes dead at one. The log holds
only counts, marks, the bad blocks and the partition tables: no file of the
user's. It answers: how many chips, which blocks are protected, how the
bootloader's and the system's parts lie, how long a page takes (R1124, R21).
A chip that doesn't answer is an answer too: nothing else is tried in that
run.

## Run 3, the battery session's: the first sleep (`rp-power` with `RP_POWER_SLEEP`)

Its code is on `claude/all-drivers-re-77bef3` only: the kits don't carry it until it has run.

*For the user:*

- The screen goes dark and **stays dark for the whole test**.
- The Axim sleeps for 5 seconds and wakes by itself, then sleeps again for up
  to 20: press **power** once after about 30 seconds from the start.
- In about a minute the PC says how it went.
- **It may not come back.** Whether Dell's start-up program hands the device
  back to us after a sleep is what this run finds out. If the PC hears nothing
  for two minutes, press reset. Windows Mobile then starts as always; nothing
  on the Axim or the card is changed.

*For the session:* last of the three, because it may need the reset. No
voltage pin is written, but in sleep the chip itself takes the core's power
away and the bootloader gives it back: that is what Dell's own sleep does each
night. The log is on the card before each sleep and right after each wake. It
answers whether the way back at `0xA8200000` holds, what the bootloader leaves
in every register, and whether memory is kept. The OS's own sleep (rows 1.5 to
1.11, 2.4, 22.2) is built from that list.

## In other sessions' runs, not here (2026-12-25)

- The infrared part's draw, off against on: the battery session's parts run.
- The radio's sleep between uses (`RP_BT_SLEEP`): the rule 0 session's, with
  the Bluetooth driver. It needs the headset and the controller: the radio's
  sleep must not drop a link.

## Asked of every start log, no run of its own

- GPIO86 and GPIO87 read 1/1 in four of 82 saved logs: which attachment, or
  the dock, does that.
