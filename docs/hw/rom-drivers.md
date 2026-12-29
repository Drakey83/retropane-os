# Which of the ROM's programs are hardware drivers (R740)

Beside the checklist, [device-rule0.md](../design/device-rule0.md), which is
written from `docs/drivers/`: what no record holds is kept here.

**How the list was made (2026-12-25):** from the ROM, not from memory. The
A08 ROM (Windows Mobile 6.1, the user's) holds 510 programs. Three nets,
joined: (1) every driver its registry loads; (2) every program whose code
holds the address of a hardware register, the board's CPLD or the drivers'
shared memory (29 of the 510 do); (3) the panels and helpers that act on
those. `cargo xtask drivers` (a CI step) fails while a program on that list
has no section here, a job has no state, or a cited page doesn't exist; it
counts the table, so the totals below can't drift.

## Programs above the drivers

Not hardware drivers: they ask the drivers above, or have no hardware on this
device. Listed so nothing in the ROM with a driver's name is passed over.

| Program | Why it isn't on the list above |
|---|---|
| `fsdmgr.dll`, `cachefilt.dll` | file systems over any disk; ours is `kernel/fat` |
| `ndis.dll`, `cxport.dll`, `unimodem.dll`, `wzcsvc.dll` | Windows CE's network layers |
| `btd.dll`, `btdrt.dll`, `bthhid.dll`, `bthidsvc.dll`, `bta2dp.dll`, `bthasplugin.dll`, `bthsc.dll` | Microsoft's Bluetooth layers above 19; ours is `services/bt` |
| `gpsid.dll` | shares a GPS receiver; there is none built in |
| `giisr.dll`, `ceddk.dll`, `initvmmap.exe` | helpers the drivers share |
| `sio950.dll` | for a serial chip in a card |
| `winscard.dll`, `wendyser.dll` | smart card readers; none here |
| `SDAutoRun.exe` | runs a program found on a card |
| `ThumbCom.dll` | picture and video thumbnails, despite its name |
| `SystemInfo.exe`, `WLANUtility.exe` | settings panels |

## The order of work

1. **Write down what is already read** (docs/hw), the new finds first.
2. **Finish reading** what is `part` or `unread`: flash's map, wear and
   protected areas; resume; the power manager's table; VGA out; the radio
   lights; then the small ones.
3. **Build the missing jobs** that need no new fact from the device: the hold
   switch, the headset button, the battery latch, the lights, card in and
   out with the slot's power, dock and battery brightness, the backup cell.
4. **Suspend and resume**, the largest gain, then alarms from sleep.
5. **The flash, reading only** (R1124).
6. One list of device runs for all of it, one test card.
