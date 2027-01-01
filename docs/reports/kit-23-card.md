# Kit 23: its test card (2026-12-31)

**Built from f075f1cdf on 2026-12-31, 219 files, each checked against its sum; the system's file begins `722540f02d543e3d`.
Not loaded.** It goes on the X51v only after this card is read and the word "ready" is given. Most of it has run on the
PC and in the emulator only; what has run on the X51v says so.

## Holds it back

- **The SD card (R1438).** Two older cards lost data when RetroPane wrote to them. The new PNY card lost none, written
  either way (185 files compared, 0 bytes wrong). So the cards are the likeliest cause, not a proven one. New: a notice,
  "SD card is failing", from the second place on a card that reads badly. It can't catch a card that quietly hands old
  data back.

## Not in this kit yet

- **LegacySync's VPN page** (picked, R1145).
- **File Explorer's writing:** copy, move, rename and delete are built and switched off; its Trash can page, UNDO and red
  delete card (picked, R1352) come with them. So are its PC place and small pictures (R1361, R1360). Some of its lists
  still have a hard edge (R1491): that look is to be picked from pictures.
- **Real sleep.** The screen goes off and the processor idles; the sleep itself needs its own yes (R372).
- **The light that follows the picture** (R1489): built, off, to be judged by eye.
- **System's gauges:** the missing "Battery" label, a tap that opens the app, processor and graphics dials.
- **The front buttons turning the carousel to their own card,** and what's playing on the black clock.
- **LegacySync's "Make smaller"** for a recording, and its Linux app.
- **Off until the X51v has shown them:** the notification light, the dock's serial port, the SD slot's and the infrared
  part's power off, faster timing for the CF card and the graphics chip, the Bluetooth radio's sleep.

## In it: battery and drivers

| What | Shown where |
|---|---|
| Eight savings, on by themselves once a start is good, off after a start they spoiled | the X51v, in measuring runs; not as a kit |
| The standby clock in 8 colors | the X51v, 78 times in and out with no fault (R1495) |
| The screen brought up again after a run that ended with it off | the X51v, twice (R1498); not yet seen by eye |
| Today's moving sky stops when left alone (Weather, Settings, "Sky left alone") | the PC |
| The graphics chip asleep on a still page with a song playing | the emulator, four of four (R1497) |
| Less work before each rest (R1253) | the X51v, with other mends: 92.6 % for a film |
| Faster SD writes | the X51v (2026-12-30) |
| The first sound sooner: 108, 91, 91 ms, Dell 161 | the X51v (2026-12-31) |
| Windows Media 9 films drawn by the processor's media unit | the PC, picture for picture; the X51v: 508 pictures in 20 s, none left out (42 before), the sound without a break, at 82 % of the processor, Dell 81 % |

**Better than Dell's by the same test on the X51v: 4 of 27 drivers.** The rest are owed a test, or behind.

**If something goes wrong** (a freeze, a dark screen, no wake): press reset. If Dell's restore screen shows, press the
Mail button (No), never Contacts. A start cut off in its first two minutes should switch the savings off by itself the
next time and say "Battery savings off"; that hasn't run on the X51v.

## The test

Out of the dock, the PNY card and the CF card in.

1. **The standby clock.** Leave Today alone on battery for a minute. Is the clock right in its 8 colors? Touch it: does
   Today come back at once, in its right colors?
2. **A screen left alone.** Radios and music off, Today still for ten seconds, then touch it. Does the first touch count?
   Once more after the screen has gone dark.
3. **The sky.** It slows to a stand after about a minute. Weather, Settings, "Sky left alone", Moves: does it go on?
4. **Music in the dark.** Play a song, let the screen go dark for ten minutes. Any break in the sound?
5. **Films.** The Fellowship of the Ring and Monty Python, five minutes each, then a Windows Media film. Smooth, and in
   time with the sound? Jump ahead in each.
6. **The volume slider in Videos.** Tap the speaker key and drag. The film's lowest ten lines are black while it shows on
   the page: is that all right?
7. **Both cards on the PC.** Dock it with RetroPane running: both cards show in This PC within a few seconds, with no
   question asked.
8. **Start and shut down.** The globe and a sound each time? A smooth shutdown?
9. **Opening and closing.** Six apps, from the carousel and from Today. Does any opening stop halfway?
10. **Lists.** Swipe hard through Contacts, Songs and the radio dial, then slowly with a light touch. Does any still stop
    or jump?
11. **Lyrics.** A song with none on the card, on the dock or Wi-Fi: found and shown? In time with the voice, also after a
    pause?
12. **Radio.** Stations show their own logos. A station with accents, Greek or Russian in its titles reads right.
13. **Bluetooth off stays off** over a restart.
14. **Classic's widgets:** Slide show, Stopwatch, Game, Radar and Radio, each added by a held finger on the page.
15. **Games.** Every game on the cards is on the page, RetroPane's own with the light under them. Half-Life into a map,
    then Power held for three seconds: Today back? Once more with the CF card out (R1285): does it still start, and come
    back?
16. **File Explorer.** Both cards' folders; a tapped song, film or picture opens in its app.
17. **Apps open as fast as before** (R1189): each app is read straight into its own memory now. Any that opens late?
18. **Weather's day page.** 10 Day, a tap on a day: the large picture right, light and dark?

Two that can't be asked for on purpose or aren't whole: "Half-Life has stopped answering" (R482) comes only if the game
hangs for five seconds, with Wait and Close game; and an old program can be recorded, but LegacySync as installed can't
make the video of it yet (R1351).

Read from the log by Claude, nothing to time: how often a still screen wakes the processor, gaps as apps open, each film's
share of the processor and its late pictures.

## Checks before it may be called built

| Check | State |
|---|---|
| `emu-savings`, `emu-volts`, `emu-dark`, `emu-runout`, `emu-still alarm` | passed, 9a86e464a |
| `emu-still walk` | passed, four of four, 993b55f63 |
| `picks`, `stacks`, `os-build`, Half-Life and the kit's own checks | passed, f075f1cdf, the kit's own commit |
| `emu-clock alarm`, `emu-today-sound`, `emu-today-hs-sound` | passed, 658614da9 |
| `emu-music-headset` | failed, 658614da9: Bluetooth switched off, Music went on naming the headset. Mended. Then, c396f6474: with no Wi-Fi files on the card the Wireless button never reached Bluetooth. Mended: passed, 4dbf1bd3c |
| `emu-today-wifi`, `emu-today-btpad` | passed, 658614da9 |
| `emu-today-cards` | failed, 658614da9, by the check itself: it looked for the system's log on the CF card, and it goes to the SD card. Corrected (R1501): passed, 9c02bf2fa. Not run by it: the SD card lifted or changed, and its lock tab (the emulator can't); the CF card pulled with the system's log on it |
| `emu-game`, `emu-game --cf`, `emu-press`, `emu-os-cards`, `emu-legacysync`, `emu-apps` | passed, 658614da9 |
| `emu-today-sound`, `emu-videos` with the film card, `emu-volts 104`, `emu-legacysync` | passed, 3a6558caa |
| `emu-wakes` | passed, 658614da9, wrongly: its own lines showed a notice waiting in the dark keep the loop at 10 rounds a second (R1502). Mended and the check made stricter: passed, b8d858a65, 4 rounds a second in the dark |
| `emu-game --hang` (the "stopped answering" question) | passed, b8d858a65 |
| `emu-savings`, `emu-runout`, again on the kit's own code | passed, f075f1cdf |
| `emu-dark`, again | passed, b8d858a65 |
| `emu-still alarm`, again | passed, f075f1cdf |
| `emu-volts`, `emu-music-headset`, `emu-today-wifi`, again on the kit's own code | passed, f075f1cdf |
| `emu-still`, whole, b8d858a65 | the pages left alone fine (93 to 95 % at the low voltage); its radar part failed, and **the check was at fault, not the OS**: it was built as a board with no PC, so the radar asked nobody for its pictures. With its dock there (`1fe5fe345`) it passes: 149 steps in order in 65 s, the chip asleep 1,535 times between them |
| An old program's start on the X51v | **stopped it dead, 2026-12-31** (R1505), in a test image of the same code. **Cause found: the savings had turned off the USB host's clock, and taking the cards back from the PC uses it. The kit built from f075f1cdf has this fault, in the dock too: it is never loaded.** The mend ran clean on the X51v on 2026-12-31; the kit is owed a new build with it |
| `cargo xtask ci` | red: R1490 (four sleep values need a sleep run), R1491 (File Explorer's look) |

`ci` is asked for by a push, not by a kit on the card; both of its red checks are said here, not passed over.
