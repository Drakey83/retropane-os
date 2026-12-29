# The drivers' runs: test cards

R1151. One run under Windows Mobile for Dell's figures, one under RetroPane
for ours, the same tests. Neither starts before the decision is ready, and
only the coordinator's session loads them (after kit 20 and the battery
session's run). Nothing here changes a voltage, passes 624 MHz, writes the
flash, formats a card or deletes a file of the user's; the test files made
on the cards are removed again.

## Which run settles which driver (2026-12-26)

18 of the 19 built drivers are not proven better than Dell's. Nobody knows yet
which of them ours wins. A driver counts only when **every** figure in its
record is ahead on the X51v, so four sittings take care of most of what is
owed, and what they leave is named. Every load still waits for the user's
"ready".

### The sittings

| Sitting | His hand | How long | Ready? |
|---|---|---|---|
| **1a. At the loader, the X51v in the dock, both cards in:** `rp-mbx`, `rp-tabench`, `rp-storfast`, then `rp-tone` once more | None for the first three, but the user stays beside them (they step the 2700G's clock and the CF slot's power). For `rp-tone` the user listens: 30 s, which of A to H popped | about 3 min, and the loads | **Ran 2026-12-26**, the first three: 2D, CF and SD reads ahead, SD writes and 3D behind ([report](../reports/runs/2026-12-26-drivers-1a.md)). `rp-tone` with the user listening: its log isn't in yet |
| **1b. The same place:** `rp-usb`, the PC timing it | None | about 5 min | **Not yet**: run 2026-12-26 with no figure, Windows never opened its port, and it had to be reset by hand. Run again the same day with a USB number of its own: the port opened at once, and Windows refused the 16 MiB in one write. Mended since (pieces of 256 KiB; no order for 2 minutes ends it at the loader), not run; passing in the emulator proves nothing about Windows |
| **1c. The same place:** `rp-wmthreads` on a test build of the whole OS | One tap, on Half-Life's icon | 1 min, and the OS's load | **Not yet**: it passed in the emulator (the late wakes there were the PC's clock: 2 us at most without it), but it needs a kit with the support for old programs. On the card it takes the place of Half-Life's own program file, which has to be put back after |
| **1d. The same place, six loads:** `rp-mbx` (torn pictures); `rp-blend`; `rp-tabench` (the textured frame straight into the screen, triangles with depth, then Dell's words); `rp-storfast` (where an SD write's time goes, five files made and removed, then the CF card's timings); `rp-tone`; `rp-film` (the decoder flat out, and the clock's trim) | None | about 5 min (an estimate), and the loads | **Not yet**: see each program's emulator run below |
| **1e. One visit to Windows Mobile, one program:** `rp-wmrest`: 3D (`rp-wmtriangles`), the clock, film speed, the light and waking with no hand; then the parts together: the battery (`rp-wmstates`), Bluetooth's current, Wi-Fi (`rp-wmudp`) | None left | | **Done 2026-12-26**: two runs of it ([report](../reports/runs/2026-12-26-wmrest-2.md)), then the wake and full light by `rp-wmwake` ([report](../reports/runs/2026-12-26-wmwake.md)) |
| **2. The first kit with this branch** (kit 22 at the earliest): run 2b above | A film, the align screen, five short parts | about 4 min | **Not yet**: the test passed in the emulator (`836ba78fe`), but there is no such kit |
| **3. One long visit, Windows Mobile and RetroPane:** runs 4, 5 and 3 above, then the wakes, the lights and the keyboard | Yes, most of it | over an hour | **Not yet**, see the drivers |
| **4. Two dockings, a day or more apart,** of any kit with this branch | None | a day of ordinary use | **Not yet**: no such kit |

### The 13 drivers never compared, and the fewest visits that settle them (2026-12-26, afternoon)

Dell's figures are measured on the X51v unless it says otherwise. "Kit" is the
whole OS with this branch in it; its log gives our figure by itself.

| Driver | Dell's figure | Ours | The test, the same on both | Built? | His hands |
|---|---|---|---|---|---|
| **Touch** | 40.5 ms to a press; strays 2 px; misses by 5 px; 234 positions a second | not run | taps, a held stylus, five crosses, a drag; the kit's log | yes | align once, 10 taps, 3 holds of 5 s, one drag: 1 min |
| **Buttons** | 44.3 ms; 0 of 40 lost | not run | 20 slow and 40 quick presses of the D-pad's centre; the kit's log | yes | 60 presses: 40 s |
| **Sound** | 161 ms from off, 9 ms when on; 0 gaps in 20 s; 1.3% of the processor | not run | a sound after 15 s of quiet, one right after it; 20 s of stereo while the test keeps the processor busy, the chip's own "ran dry" flag counted; the mixer timed by itself | yes | plays a song, taps twice: 1 min |
| **Backlight** | 8 levels; the dimmest 1 of 216 counts | not run | every level asked for, the light's register read back; the kit's log | yes | the slider top to bottom: 20 s |
| **Video** | 81% of the processor; pictures a second: **no test** | 13.8% without the OS (not booked) | the same 30 s film in each one's player; the kit's log | the share: yes. Dell's speed: a program that feeds the decoder by hand, not written | opens the film: 40 s |
| **Threads** | 6,117 ns a switch | 3,631 ns between kernel threads (not booked) | `rp-wmthreads`, the same program file on both | yes; needs a kit that runs old programs | one tap |
| **Clocks and sleep** | a 10 ms sleep 1,921 us late at worst; waking 498 ms | 10.8 us in the kernel (not booked); waking not run | late sleeps: `rp-wmthreads`, the same run. Waking: the clock's alarm to the light and the picture | late sleeps: yes. Waking: our sleep has never run on the X51v (`claude/battery-sleep`) | none for the first; there and with the yes for the sleep |
| **USB to the PC** | 757 KB/s out, 537 in | no figure: it froze the X51v | the same 16 MiB timed on the PC, `usb-link.ps1` | being fixed by the coordinator | none |
| **USB devices** | Windows Mobile has no driver for them | not run | a keyboard plugged in, to its first key | in a build with `RP_TODAY_USB_HOST`, never run: the power on the connector is measured with a multimeter first (R1125) | the multimeter, then a keyboard three times: a sitting of its own |
| **The clock** | the crystal untrimmed (`RTTR` 0x80007FFF, locked), so its day is the crystal's | not run | our count against the PC's time at two dockings a day apart; the uncorrected count is Dell's day | the log line: yes. Learning the drift, what puts us ahead: not written | docks it twice, a day apart |
| **Screen** | 56.5 pictures a second, ours 60.5: ahead. Torn pictures: **no safe test** | 0 torn in 5 s | reading the display under Windows Mobile has frozen the X51v | ours: yes. Dell's: no way known that can't freeze it | none |
| **Switches** | presses that act with Hold on: not measured | not run | Hold on, 20 presses, Hold off | ours: yes, with the drivers-not-built merge. Dell's: a key count to write | 20 presses on each: 1 min |
| **Bluetooth** | 55 mA more when on; search, connecting, range and skips not measured | not run | the A50 at the same places, both timed by hand; the current by each meter | current: yes. The rest is a stopwatch: nothing to build | about 15 min over both systems |

**No Windows Mobile run needed, nine:** touch, buttons, sound, backlight,
threads, clocks and sleep, USB to the PC, USB devices, the clock. **The screen**
can have none that is safe, so it stays owed until another way is found. **Three
need one:** video (Dell's decoder speed), switches, Bluetooth.

**The visits,** each waiting for the user's "ready". Times are estimates.

| Visit | What | His hands | Settles, if we are ahead |
|---|---|---|---|
| **A, nobody there** | USB to the PC, once its fix is cleared: 5 min | none | USB to the PC |
| **B, one sitting on a kit** | The two still battery readings run first, left alone, 8 min. Then touch, buttons, Hold, sound, the film, the slider, `rp-wmthreads`; Bluetooth's current off then on, 2 min, alone | about 7 min | touch, buttons, sound, backlight, threads |
| **the same kit, two dockings** a day apart | the clock's count | none beyond docking it | nothing until the drift is learned |
| **C, one sitting on both systems** | Windows Mobile first: Hold, Dell's decoder. Then Bluetooth on both | about 17 min | switches, video, Bluetooth |
| **D, on the yes** | our first real sleep and its wake | the user stays beside it | clocks and sleep |

**B needs from the kit:** this branch, the drivers-not-built merge (Hold) and the
old programs' code. Without the last two it still gives
touch, buttons, sound, backlight and the film's share.

### The group test (decided 2026-12-26: one test for them all)

**The card to hand over is [visit-card.md](visit-card.md)** (2026-12-27). It leaves the battery run
out: that needs `RP_DRIVERTEST_BATTERY=1` and a card of its own. This section is how it was planned.

Two programs, one visit. **Neither has run on the X51v.** Any part can be begun
from the first page, each has a time limit, and a line goes to the card before
and after each. Sound is held at 5%.

| Ours: the OS built with `RP_TODAY_DRIVERS=1`, `rp-drivertest` in Calculator's place | Hands | About |
|---|---|---|
| Sound: 3 tones from off, 5 while on; then the light through every level and back to the user's | none, in the dock | 1.5 min |
| Speeds, three rounds each, inside the OS: a board chip read, the screen's refresh, 2D fill and copy, 2,000 small 3D triangles sorted by the chip itself (new in the OS: a frame that hangs is given up after 0.2 s, the chip reset and "no figure" logged; a reset that failed would leave the picture wrong or still until a reset by hand), a textured 3D frame after them, threads and short sleeps, then three files of the test's own on the SD and the CF card (`rp-group-r.tmp`, 12 MB, and `rp-group-a.tmp` and `-b.tmp`, 4 MB each, removed after; if one is there already nothing is written). Every area written is read back from the card and compared byte for byte, 4 MB inside the first file before anything else; what the test writes past the file system goes only inside that file, its place read from the card and looked at before each write; one byte wrong, or one write outside, stops all the test's writing and leaves the files to be looked at. In this build the OS's own writes never go by DMA | the same | 3 min |
| Wi-Fi: three joins, three sends of 2 s to the router, then the PC's datagrams counted (`udp-send.py --find`, which knocks until the X51v listens, and reads how far its clock is from the PC's as it does) | the same | 3 min |
| The battery, state by state, 47 against Windows Mobile's (Battery's `draws`, [slow-at-rest.md](../design/slow-at-rest.md)); the two states at the lower core voltage only with approval by name | the dock's power cable out; lifted out when the light comes back | 6 min |
| Bluetooth off then on, 75 s each, the battery read every 2 s with nothing written to the card; then Wi-Fi joined and idle the same way | none, out of the dock | 5 min |
| Touch (crosses, holds, circles), buttons (20 slow, 40 fast) | out of the dock | 2.5 min |
| Hold: on, 20 presses, off | the same | 1 min at most |
| Wireless: 8 presses, 5 s apart: twice both on, twice both off | the same | 40 s |
| Dock: in, out, in, out | its power cable back in first | 25 s |
| `clip.avi` plays by itself: the processor's share, the sound's gaps | in the dock | 40 s |
| The headset, after the program: Wireless, search, connect, one minute of a song, the skips the user counts; the OS logs the times itself | the hands | 4 min |

| Dell's: `rp-wmgroup.exe` | Hands | About |
|---|---|---|
| Windows Mobile's own ROM files read once each, not cached | none, in the dock | 30 s |
| Hold: on, 20 presses, off | out of the dock | 1 min at most |
| Wireless: two presses each time it says so, three times off | the same | 1.5 min |
| Dock: in, out, in, out, timed to the system's own status | the same | 40 s |
| Dell's video decoder flat out: `rp-wmdec`, a program of its own, feeds the library `clip-mute.wmv`'s 725 pictures; one kept, checked on the PC (`make-frames.py --check`) | none, in the dock | 1.5 min at most |
| The headset in Dell's Bluetooth Manager: search, connect, a minute of a song. Times are the taps on a bar, so within about a second | the hands | 4 min |

**What the two don't share, so nobody reads more into them.** The 2,000 triangles
have no whole-OS figure: the OS's graphics service draws no loose triangles. Windows Mobile
looks once a millisecond, our loop once a pass, so ours can only read late. Its
second press cuts both radios; ours cuts Wi-Fi at one and Bluetooth at the
next, so ours times Bluetooth alone. The flash figure is Dell's side only, with
any unpacking of the files in it, and ours (`rp-flashlook`) has not run.

**Left out:** the lights (an unproven board bit), infrared, serial, USB devices
(the multimeter first, R1125), the clock's second reading (a day or more later),
threads (a build that runs old programs), waking (the yes), torn pictures (the
read froze the X51v), VGA (no cable), USB to the PC until its fix is cleared.

### The table before it, all drivers (2026-12-26, morning)

16 of the 19 built drivers are still owed. "The minutes" are the hands or the
ears, not the loads; every sitting still waits for the user's "ready". A driver
counts only when **every** figure in its record is ahead on the X51v.

| Driver | What is left | Whose turn | His minutes |
|---|---|---|---|
| 2D | Ahead. Why the same fill is 4-5% slower at Windows Mobile's clock | this session | 0 |
| CF card | Ahead. One of Dell's values (1d); its shorter waits in the OS | this session, then 1d | 0 |
| Chip-select logic (CPLD) | Ahead | nobody | 0 |
| 3D | **Behind**, all three scenes (small triangles by 7%, since 2026-12-26): the textured frame without the copy (13.9 ms is arithmetic until it runs), triangles with depth, 2 of Dell's values (1d); whether Dell's drew all its triangles (1e) | 1d and 1e | 0, and 1e's one tap |
| SD card | **Behind** in writing: 1d times each part of a write, then the fix, then the 1a test again | 1d, then this session | 0 |
| USB to the PC | Ours: Windows never opened its port in 1b | the coordinator session (its fix) | 0 |
| Screen | Torn pictures: ours (1d); **Windows Mobile's has no safe test** (`rp-wmtears` could freeze it); 3 values copied from Linux (1d) | 1d, then this session | 0 |
| The clock | Both sides: the trim (1d, 1e); then two dockings a day apart, from the OS's own log | 1d, 1e, then kit 22 | 0 |
| Video | Pictures a second, both sides (1d, 1e); ours of the processor's share (2) | 1d, 1e, then kit 22 | 1 |
| Backlight | Built, never run: the OS now goes darker than Windows Mobile (until 2026-12-26 its lowest was about twice Windows Mobile's dimmest). Windows Mobile's levels (1e), ours in the kit (2); the slider's night mark needs the choice from a picture | 1e, then kit 22 | 1 |
| Clocks and sleep | Late sleeps, ours (1c); waking, Windows Mobile's (1e) and ours (2) | 1c, 1e, then kit 22 | 1 |
| Threads | Ours, as an ordinary program (1c) | 1c, with a kit that runs old programs | 1 |
| Touch, Buttons | Ours (2) | kit 22 | 2 for both |
| Sound | Ours (2); 2 of Dell's values (1d); one more listen for the amplifier's wait (2) | 1d, then kit 22 | 1 |
| USB devices | Any proven run (Windows Mobile has no driver) | a kit with that code, then the user plugs a keyboard in | 1 |
| Bluetooth | All five figures, both sides (runs 3 and 5) | two other branches first | about 15 |
| Wi-Fi | **Behind** when idle; joining, ours; **receiving has no safe test yet** (run 4) | run 4 | about 15 |
| Battery | **Behind** when idle (run 4); **the percentage's error** needs one full drain on each system | the battery session | about 5, then hours alone |

**In all:** about 1 minute for 1c to 1e together, about 7 for the first kit's
part, and about 35 for the long visit with Wi-Fi, Bluetooth and the battery.

**No hand at all:** everything in 1d. **One tap:** everything in 1e.

**If only one thing is run,** 1d, once it has passed in the emulator.

## The cards that were missing (2026-12-26)

### One program for the whole visit to Windows Mobile (sitting 1e)

**Its first run, 2026-12-26, stopped at its first sleep** ([report](../reports/runs/2026-12-26-wmrest.md)).
**Its second run, the same day, gave everything but the wake** ([report](../reports/runs/2026-12-26-wmrest-2.md)).

**The wake has its own program since:** `rp-wmwake`, run whole on 2026-12-26, with
full light ([report](../reports/runs/2026-12-26-wmwake.md)). Nothing of `rp-wmrest`
is to be run again. What our side still owes for both is the table at that
report's end.

**The second version, as it ran.** In the folder:
`rp-wmrest.exe`, `rp-wmtriangles.exe` and `rp-wmstates.exe`, nothing else (it
runs what lies beside it, so no Wi-Fi part). It compiles; it has not run anywhere.

**On the card, in these words:** And, for the last part: "The screen goes dark
five times and comes back by itself. If it stays dark for a minute, press the
power button once. If it then doesn't come back to the test's own white page,
stop: everything before it is already saved."

`rp-wmtriangles.exe` is a program of its own since 2026-12-26
(`TRIANGLES_ONLY`): before, it was all of `rp-wmprobe`, and only its file's
name kept it from mapping the 2700G and changing Dell's clock setting.

He opens it once.

| Part | His hand | What it gives |
|---|---|---|
| Triangles, about a minute and a half; the screen says so first | none | Which frame is in the picture after 1 to 8 back to back, every pixel of its strip counted, read twice |
| The light, about 15 s | none | Each level Dell's own SDK takes, asked for and read back from the light's own register |
| The battery, 3 min | Wi-Fi and Bluetooth off, out of the dock, READY | `rp-wmstates` |
| Bluetooth's current, 3 min | READY; Bluetooth on; READY | What Bluetooth on and unused adds |
| Last of all, five short sleeps, ended by the clock's alarm, 2 min | Back in the dock, READY (dark for a minute: the power button, once) | From the alarm to the light back and the screen drawn on; the alarm is an instant known to the microsecond, so nobody holds a stopwatch |

Each of the parts has SKIP, and ten minutes without a tap passes it over. Every part writes its log as it goes:
a program that has not ended after ten minutes ends the visit, and opened again the program leaves out any
beside it whose log is there. **It changes** one of Windows Mobile's settings, the brightness on power, and
puts it back; stopped half way, the user sets the brightness again. It writes no register.

**Left out, with the reason:**

- **Torn pictures (`rp-wmtears`).** It reads the 2700G's display block, and reads
  there froze this X51v three times under Windows Mobile on 2026-10-23
  (docs/hw/2700g.md). It must not run. Windows Mobile's side needs another way.
- **Bluetooth's search, connecting, range and skips.** Dell's Bluetooth program
  can't be called or timed from another one, so they stay the stopwatch (run 5).

An alarm's wake is not a finger's: Windows Mobile wakes for it with the screen
off, and the program asks for the screen at once. That leaves out only what the
button adds, so it favors Windows Mobile, not us.

### The same four on our side

| Figure | How | His part |
|---|---|---|
| Pictures a second | `rp-film` built with `RP_FILM=clip`, at the loader, no kit (added to 1d): the same clip, every picture decoded and checked, nothing pacing it, 30 s | none |
| The clock | The same program logs the trim. Then the OS logs its count against the PC's time as it meets the dock: two of those a day or more apart are the drift. Both systems count the same crystal, so an equal trim is an equal drift, and ours gets ahead only by learning it | none |
| Waking | First kit with this branch: the power button off and on, five times. The log gives the button's edge to the light back | 1 min |
| The light | The same kit: Settings, Screen & region, the brightness from its top to its bottom and back. The log names each step the light took. Then a line of text at the darkest: can the user read it? | 1 min |

Windows' encoder left 175 of the clip's 900 pictures out of the WMV (they look
like the one before), so each side's speed is over the pictures it really
decoded. The 81% of the processor Dell's player took was with those 725
pictures; ours will be over all 900, which favors Dell.

### USB devices (`usb-host.connect`)

A kit with the USB devices' code. **The user:** plugs the keyboard into the host
cable, waits for the first letter the user types to show in Notes, pulls it out;
three times. 1 minute. The log must say when the device was first seen on the
port as well as when it joined: that line is missing today and is one line on
that code's branch.

## Run 1, Windows Mobile (about 20 minutes, 6 of them the test)

**This program has never run on the Axim**: the first run is also its first
test. He stays beside it for the whole run.

**Before:** headphones out, the X51v in the dock at our loader, Bluetooth
and Wi-Fi off under Windows Mobile.

| Step | What the user does | How long |
|---|---|---|
| 1. Files | Nothing: the coordinator puts the loader in drive mode, copies `rp-wmdrivers.exe` and `clip.wmv` to the folder `rp-wmdrivers` on the SD card, compares both by hash and ejects the drive | 2 min |
| 2. Into Windows Mobile | Nothing: the coordinator restarts the Axim into it and waits for ActiveSync | 2 min |
| 3. Align | Settings, System, Screen, Align Screen, once | 1 min |
| 4. Start | File Explorer, SD Card, `rp-wmdrivers`, taps the program | 30 s |
| 5. Part 1 | Nothing, hands off: it plays quiet notes, then a short film | 2.5 min |
| 6. Part 2 | Taps when asked, then presses each cross as it shows, holds a moment, lifts: ten in all | 20 s |
| | Holds the stylus still on the last cross | 3 s |
| | Drags the stylus around | 3 s |
| | Presses the middle of the D-pad: 20 slow presses, then 40 quick ones | 40 s |
| 7. **"Done" shows** | Says "Done" in the chat, then leaves the Axim alone | |
| 8. USB | Nothing: only now the PC runs `tools/wmbench/rapi-speed.ps1`. It refuses to start until the program's log says it finished | 2 min |
| 9. Back to our loader | File Explorer, starts our loader as always | 1 min |
| 10. The log | Nothing: the coordinator reads it off the card | 2 min |

The times of steps 1, 2, 9 and 10 are estimates.

**If the screen stops for a minute:** a soft reset, nothing else, then says
so. The program only reads the chip's registers, but Windows Mobile can turn
the sound or keypad part off in the moment between its check and its read,
and what the X51v does then isn't known: a hang that a soft reset clears is
the worst expected. What it had measured by then is on the card.

The program keeps Windows Mobile awake from its start until its "Done"
screen closes, 4 minutes after it shows.

Gives Dell's: first and next sound, gaps, the processor's share, touch delay,
miss, jitter and rate, button delay and lost presses, what its video player
takes of the processor, and its USB speed both ways. Its log is
`rp-wmdrivers/rp-wm-drivers.txt` on the card.

Already measured, not run again: thread switches, late sleeps, 2D fills and
copies, SD and CF files (`local/rp-wm-baseline-stock.txt`, 2026-10-23).

## Run 1b, the short redo under Windows Mobile (about 12 minutes, 3 of them the user's)

**Done 2026-12-25**, every part good on its first try, USB too ([the
run](../reports/runs/2026-12-25-wmredo.md)). Kept for its words: run 2's touch
and button parts use the same screens, and its USB part needs `usb-link.ps1`'s
plain transfer answered by RetroPane, which isn't built.

Asked for on 2026-12-25. Buttons, touch and USB only: run 1's sound and film
figures stand. **New code that has never run on the Axim**, so the user stays
beside it. It waits for the user's "ready" like every run.

**Before:** as run 1: headphones out, in the dock at our loader, Bluetooth and
Wi-Fi off. No setting to change.

Every part explains itself on the screen and starts with the tap (run 1 didn't,
and what to do was not clear). A part with too few or odd presses gives no
figure and offers AGAIN or GO ON.

| Step | What the user does | How long |
|---|---|---|
| 1. Files | Nothing: the coordinator copies `rp-wmredo.exe` to a new folder `rp-wmredo` on the SD card, compares it by hash, ejects the drive and restarts into Windows Mobile | 4 min |
| 2. USB there? | Nothing: the coordinator looks for the Axim's network address (169.254.2.x) on the PC, 2 minutes at most, and tells the user at once if USB is out | up to 2 min |
| 3. Start | File Explorer, SD Card, `rp-wmredo`, taps the program. The first screen lists the five parts; tap | 30 s |
| 4. 10 crosses | Presses each cross's middle, holds a moment, lifts | 20 s |
| 5. Hold still | Presses a cross and holds still while the seconds count down: three times | 25 s |
| 6. Draw circles | Big ones, until it says LIFT | 5 s |
| 7. 20 slow presses | The middle of the D-pad, about once a second, to **20 of 20** | 20 s |
| 8. 40 fast presses | The same button as fast as the user can, to **40 of 40** | 10 s |
| 9. **"YOUR PART IS DONE"** | Writes "done" in the chat. Stays in Windows Mobile, the Axim in the dock, and does NOT start RetroPane's loader | |
| 10. USB | Nothing: the PC runs `tools/wmbench/usb-link.ps1` | 2 to 5 min |
| 11. **"ALL DONE"** | It stays up until the user taps. Only then back to our loader. It also says so when USB couldn't be tested | 1 min |

Times are estimates. If the user is told in the chat that USB is out, the
user can leave from step 9 on. After a minute with no change on the screen:
a soft reset, nothing else.

- **The log** is `rp-wmredo/rp-wm-redo.txt`; the PC's is
  `local/rp-wm-usblink.txt`.
- **Buttons:** each press the controller saw is matched with the messages for
  it; the second key code Windows Mobile sends for that button isn't counted.
- **Hold:** Windows Mobile sends nothing while the pen stays put, so the
  position it last gave is read every 10 ms and its distance from the median
  counts (`touch_wander`). 0 would then be a real 0.
- **USB without ActiveSync:** in run 1 the Axim left USB at 22:09:57, before
  the PC asked at 22:11:00, so nothing was there to answer; no fault shows on
  the PC. The program answers on that
  network itself, so nothing about ActiveSync, "USB to PC" or the PC's
  firewall is touched. It listens on the cable's address alone, while its
  "YOUR PART IS DONE" screen is up (10 minutes at most); it writes one file of its own and deletes it. With no
  network there after 90 s the PC gives up, and USB stays unmeasured.

## Run 2a, RetroPane's small programs (needs no kit)

**`rp-threads` and `rp-tone` ran on 2026-12-26** at 1:25 AM and passed ([the
threads](../reports/runs/2026-12-26-rp-threads.md)); nobody was there to hear
`rp-tone`'s pops, so it plays once more. The rest passed in the emulator and
waits for the user's "ready".

**Before:** both cards in, headphones out, the X51v in the dock at our
loader; the volume does not matter (the test plays at 5%). **He is at the
Axim for all of it**: `rp-mbx` and `rp-tabench` step the 2700G's clock
(74.75 MHz at most, as the OS runs it) and `rp-storfast` turns the CF slot's power off and on.
If a screen stops for a minute, a soft reset, nothing else.

| Program | What the user does | How long |
|---|---|---|
| `rp-threads` | Nothing | 10 s |
| `rp-mbx` built with `RP_MBX_RATES=1` | Nothing | 2 s |
| `rp-tabench` built with `RP_TABENCH_WM=1` | Nothing: a textured picture, then a screen full of triangles, twice each | about 1 min (an estimate) |
| `rp-storfast` built with `RP_STORFAST_FILES=1` | Nothing. **Both cards must stay in**: it writes two test files on each card (`rp-file-a.tmp`, `rp-file-b.tmp`, 4 MiB each), reads one back and removes both. If either is already there it writes nothing on that card and says so | 30 s |
| `rp-tone` built with `RP_TONE_WAKE=1 RP_TONE_LEVEL=5` | Listens: the screen names each wake A to H, then a short note plays. **After the run** the user says which of the eight letters popped or clicked before the note | 30 s |
| `rp-usb` built with `RP_USB_LINK=1` | Nothing: the PC runs `tools/wmbench/usb-link.ps1 -Com COMn`, the orders Windows Mobile was timed with | about 5 min |

Loading each program and reading its log comes on top.

Gives ours: thread switches and late sleeps; 2D fills and copies at Windows
Mobile's clock and at the OS's; Windows Mobile's two 3D test scenes (Dell's
figures are known since 2026-10-23); the SD and CF file speeds; the shortest
waits for the CF slot, the panel's identity and the codec; how fast sound can
wake without a pop; USB both ways.

**`rp-storfast`'s test files can't land on the run's log.** The loader makes
the log's file, whole, on each card before it starts the program; the log
then only writes sectors inside that file and stops at its end
(`hal/x51v/src/cardlog.rs`), so it takes no new space during the run. The
test files' space is looked for in the card's table with the log's file
already in it, nothing else is written between the look and the link, and the
link refuses if any of that space was taken meanwhile. R1162's fault needs a
second file given space in between: this program has none.

### Sitting 1d, six loads (needs no kit)

Nothing here changes a voltage or passes 624 MHz. The 2700G runs at the two
speeds it already runs at, and in `rp-tabench` for a few seconds at
Half-Life's 125.67 MHz, divide 1 (proven on the X51v since 2026-11-16:
`local/half-life/run51-load.txt`, and 1,200 frames in run 32). **Before:** as
run 2a, headphones out, **both cards in**. Sound at 5%. **He does nothing**; a
quiet room helps `rp-tone`.

| Program, built with | What the screen shows | What it settles | How long (an estimate) |
|---|---|---|---|
| `rp-mbx`, `RP_MBX_SCROLL=1` | A picture scrolls | Torn pictures, our side | 10 s |
| `rp-blend`, `RP_BLEND_SIGS=C` | Three lines of text and tiny dots | `display.svctrl`, `display.svctrl-filter`, `display.vscoeff`; whether films get the sharper tables computed for this chip | 30 s |
| `rp-tabench`, `RP_TABENCH_DIRECT=1 RP_TABENCH_WORDS=1` | A textured picture and screens of triangles | `3d.textured`, `3d.triangles` (without the copy, with depth), `3d.tsp`, `3d.ta-table` | 1 to 2 min |
| `rp-storfast`, `RP_STORFAST_PARTS=1 RP_STORFAST_COMMANDS=1` | Text | Where an SD write's time goes (five test files made and removed), `cf.mcmem1` (the CF card only read) | 1 min |
| `rp-tone`, `RP_TONE_COPIED=1 RP_TONE_LEVEL=5` | Four quiet notes | `sound.i2s-on`, `sound.mic-boost` | 30 s |
| `rp-film`, `RP_FILM=clip` | A film, faster than life, no sound | Pictures a second; the clock's trim | 30 s |

**All three below ran 2026-12-26 at 12:26 PM and count** ([the report](../reports/runs/2026-12-26-drivers-visit-2.md)); nothing of them is to be run again as it is.

**Run 2026-12-26 (visit 1); still open from it, three loads for the next visit**
(no clock or voltage new to the X51v, both cards in, headphones out, 5%):

| Program, built with | What the screen shows | What it settles | How long (an estimate) |
|---|---|---|---|
| `rp-tabench`, `RP_TABENCH_SPOT=1` | Screens of small triangles, four kinds | Whether small triangles at Half-Life's clock are drawn wrong, read wrong or neither: four kinds at four clocks, 20 frames each, the wrong pixels counted and placed, a wrong setting again with the CPU off the 2700G's memory; and which pixels Dell's `0x85C` bits drop (`3d.ta-table`) | 1 min |
| `rp-blend`, `RP_BLEND_SIGS=C` | Three lines of text and tiny dots | The scaler's three values. **It counts only with both lines** "P10R 8 of 8 holes read their colours" and "RETROPANE-BLEND-PHASE: DONE - every hole read its colours"; without them it is no result (it says FAIL and stops at the first hole that doesn't read) | 30 s |
| `rp-tone`, `RP_TONE_MIC=1 RP_TONE_LEVEL=5` | One line of text; 20 quiet notes of about two seconds | `sound.mic-boost`. **It counts only with** "RETROPANE-TONE-MIC: DONE - 4 of 4 boosts recorded whole"; the emulator has no microphone, so there it says FAIL | about 100 s; a quiet room |

**The emulator can't show:** whether the scaler's holes read (its checksum is
always 0, so there `rp-blend` only shows that it stops and says so), a wrong
3D pixel at a clock (it draws alike at all), torn pictures (it draws each picture whole), any
time, and the film: it has no decoder, so there `rp-film` only shows that it
gives up safely and comes home.

**`rp-film`'s last line on the X51v:** "1 of 1 films right in every picture" is
the decoder's answer. The clip has no sound, so "0 of... plays as they must be"
after it is expected (a play asks for a sound clock) and is no failure.

## Run 2b, the OS's part (with the first kit that holds this branch, not kit 21)

| What the user does | How long |
|---|---|
| Plays `clip.avi` in Videos to its end, not full screen | 45 s |
| Settings, Screen & region, Align screen, done twice (the second says how far the first was off). After the next start the log says whether the alignment was kept | 30 s |
| Opens **Calculator** from Start: it is the drivers' test for this run. The five parts the user did under Windows Mobile, in the same words: 10 crosses, 3 holds, circles, 20 slow presses, 40 fast. Each waits for the tap; one that can't be judged says why and offers AGAIN or GO ON. It ends on YOUR PART IS DONE: a tap closes it | about 2 min |

**On the PC:** `cargo xtask drivertest list` names every file the run needs
on the card, sending nothing; `cargo xtask drivertest on` at the loader sends
those the card doesn't hold (the test in Calculator's place). The image is then
loaded by a file **not** named `rp-today`: that name sends every app again,
Calculator over the test. `cargo xtask drivertest off` after the run. `cargo xtask emu-drivertest` does the whole of it in the
emulator first. The test is `images/drivertest`; it is on no kit.

Two differences from Windows Mobile's, neither in ours' favor by design: a
held pen is looked at each tick (about 30 ms, there 10), and the delays come
from the OS's log, over every touch and press of the run, not the test's
alone. A press the OS never saw at all shows only as a count under 20 or 40.

Gives ours, from the OS's log: sound, touch and button delay, lost taps, and
video's share of the processor.

## Run 3, Bluetooth's sleep (not ready: its code is on another branch)

Needs the headset and controller, and its own ready. Dell tells the radio it
may sleep between uses; ours never has. The run finds whether that saves
current and which timer is best, without dropping a link.

| Step | What the user does | How long |
|---|---|---|
| Current under Windows Mobile: Bluetooth off, then on and unused | Turns Bluetooth on when asked | 2 min |
| The same in RetroPane: off, on as today, then on with each sleep timer tried | Nothing; on battery, off the dock | about 6 min |
| The headset, with the best timer | Connects it, listens to a song at 5% for a minute, pauses a minute, plays again: any skip or drop? | 3 min |
| The controller, the same way | Leaves it alone for a minute, then presses buttons: any missed or late? | 2 min |

The log counts the radio's sleep and wake bytes: none means it never slept,
and the current then says nothing about sleeping. A dropped link or a late
button means that timer is out, whatever it saves.

## Run 4, idle Wi-Fi: ours before and after, then against Windows Mobile

**Not ready.** Still to pass: the emulator's three Wi-Fi runs, the full check,
and the coordinator's place. Then the ready. Times are estimates.

### Part A, ours before and after (about 31 minutes, the normal network)

This says whether the fix works, so it comes first. Nothing on the router
changes. Bluetooth off, the X51v in the dock at the loader, charged.

| Step | What the user does | How long |
|---|---|---|
| A1. `rp-radios`, built with `RP_RADIOS_IDLE=1` | When the screen says so, pulls the dock's **power** cable and leaves the USB cable in. Then leaves it alone | 3 min |
| A2. The OS, a kit with `a0fb2487d` in it | Wi-Fi on and joined, music stopped, nothing played since the start. On Wi-Fi's page sets **Power save** to OFF, then AUTO, then OFF again, and leaves the Axim alone **8 minutes after each**. Then turns Wi-Fi off in Settings and leaves it alone 4 more. The screen dims to its clock after a minute: expected | 28 min |
| End | Plugs the power cable back in | |

A1 holds the before and the after in one run: "awake, all beacons read" is what
kit 20 did, "awake" shuts the beacons out, "every beacon" dozes as Dell's
does, every 5th and 10th are ours to try. Each is pinged ten times: one that
loses pings is out, whatever it saves. If fewer wakes save more than the
readings' spread, the OS uses them.

A1 sleeps the processor by its own loop, so only A2 is the OS's figure. A2's
plan is the battery session's (2026-12-25). The OS logs one reading a minute;
those before "standby: up" are at another light, and those with the sound chip
on are left out: about 6 a state, 2 or 3 with Wi-Fi off. The one saving measured
so far is about 32 mA, near what this can see, so A1 is the finer figure.

- **Auto's saving** is the mean of the two OFFs less AUTO, with the spread. The
  second OFF shows whether the battery itself drifted: if the two OFFs differ by
  more than the saving, it is not proven.
- **AUTO counts** only if the log says and near 60, with no "kept awake" line;
  OFF only if it shows no doze.
- If no kit has the fix yet, A2 waits for that kit.

### Part B, against Windows Mobile (about 14 minutes, on the guest network)

Windows Mobile on this X51v can't join a network with WPA. His router has a
guest network (2026-12-25), so both systems are measured on that
one, open for the visit only. **His normal network is not touched.** He has
not been asked to change anything yet.

**What an open guest network exposes, told to the user first.** While it is
open:

- anyone nearby can join it and use the internet;
- what the Axim sends that isn't encrypted by itself can be read nearby, so no
  sign-in and no browsing on it during the test;
- the other devices are out of reach only if the router keeps guests away from
  them. **The user checks that before opening it** (the router's setting is
  often called: it must be off; then, from a phone on the guest network, the
  PC must not answer). If guests can reach the devices, B doesn't go ahead.

| Step | What the user does | How long |
|---|---|---|
| B0 | Checks the setting above, takes the guest network's password off, tells the PC's session its name | 3 min |
| B1. `rp-radios`, built with `RP_RADIOS_IDLE=1` and `RP_RADIOS_NETWORK=<its name>` | Pulls the power cable when told; leaves it alone | 3 min |
| B2. Windows Mobile, `rp-wmudp` | Joins the guest network, brightness left alone, Bluetooth off, the power cable still out; opens the program; leaves it alone | 3 min, and Windows Mobile's start |
| B3. Windows Mobile, `rp-wmstates` (the battery session's, from its own folder) | **Lifts the Axim out of the dock altogether, no cable in it, USB neither**; Wi-Fi and Bluetooth off; opens it; leaves it alone until it says DONE. The light goes off, then full: expected. Then back in the dock | 3 min |
| End | Power cable back in; **turns the guest network off or puts its password back**; makes Windows Mobile forget it, so it never joins an open network of that name by itself; starts the loader | 1 min |

B3 needs no network: it goes ahead even if the guest network doesn't. Its build,
sha256 and what a good end looks like: `wmstates-card.md` in the shared notes.
The file is the one from `f103d94a3` (sha256 `708f4d22...62af12`), never the
older `a2682599...`. **Not cleared yet:** the loading session reads it first. It
is run once: if the user opens Windows Mobile sooner for something else, it goes
with that visit, the battery session is told, and it is left out here. "On AC
power: stopped" means the cable was in: pull it and open it again.

| Number | RetroPane | Windows Mobile |
|---|---|---|
| Idle, Wi-Fi joined, mA | A1, B1 at each way of dozing; A2, the OS itself | B2 |
| Idle, Wi-Fi off, mA | A1, B1, A2 | B2 |
| **Wi-Fi's own share** (the first less the second) | A1, B1, A2 | B2 |
| The light they were read at | A1, B1: percent and the PWM's counts; A2: its log | B2: its own setting |
| Sending, kbit/s | `rp-wifistart`, 2026-12-09, not run again | B2 |
| Off to joined with an address, ms | `rp-radios`' joins, not run here | B2, three times |

B1 against B2 is the fair pair: the same network, minutes apart. The shares
compare even if the lights differ; the plain idle figures only at the same
light (Windows Mobile left its PWM at 137 of 216, our 80%, on 2026-10-11).
B2's "off" reading and B3 give the battery session Windows Mobile idle, busy
and with the light off, at a logged light (R659).

**Receiving is not in this visit.** The PC would have to reach the Axim, which a
guest network that keeps its guests apart rightly refuses. `RP_RADIOS_RX` and
`rp-wmudp` (with a file `receive.txt` beside it) keep the test; Dell's receive
speed stays unmeasured until there is a safe way.

### If the user would rather open nothing

Part A and B3, against the Windows Mobile figures already read: 341-350 mA joined
and idle (2026-12-09, `rp-wmudp`), 157-168 mA idle with Wi-Fi off (R659's
table). They come from different runs, another network and no logged light. So
they can say what the fix saves, and roughly how far we still are; it can't
prove we beat Dell's, and `wifi.idle-current` stays "not proven".

**The battery session's voltage run is not in this visit's images.** Approval is
for one run of that build alone, with its own ready. It can follow in the same
sitting, last, because if it stops it ends in Dell's restore prompt.

## Run 5, Bluetooth against Windows Mobile (about 15 minutes)

Needs the headset, the controller and a phone's stopwatch: Dell's Bluetooth
program gives no times of its own. Each part first under Windows Mobile, then
under RetroPane, everything in the same places, Wi-Fi joined in both.

| Step | What the user does |
|---|---|
| Search, three times each | Headset and controller set to be found. Starts a search and the stopwatch together, stops it when both are listed. Says how many were listed |
| Connect, five times each | The headset paired before and on. Taps it, stops the watch at its connected sound. Says which tries failed |
| Skips | A song for 60 s, the headset beside the X51v. Counts the skips |
| Range | The song playing, walks away through one doorway until it breaks up, paces it out |

RetroPane's log times its own searches and connections too, so the stopwatch's
own delay shows. **Not ready until the headset's sound, which another session
is changing, is settled:** a run before that measures code that is going away.

## After the runs

1. The logs are copied to the main checkout's `local/`, a report goes in
   `docs/reports/runs/`, and each record gets its `[[measure.dell]]` and
   `[[measure.ours]]` rows. `cargo xtask drivers` works out who won.
2. The waits that passed replace Dell's in the code, one step longer than
   the shortest that worked.
3. A driver that loses stays owed and is worked again.

Not covered by any run yet: Wi-Fi receiving and the battery percentage's
error.

## Two copied values that reading did not settle (2026-12-25)

- **`cf.mcmem1`:** half answered. As the command timing it can't matter: a
  64-sector command takes 3-5 us of a transfer whose data words alone take
  2,961 us (`local/rp-storfast-C10.txt`). But a card with no timing of its
  own proven also moves its data at it, and no run has tried a better
  starting point for such a card. It stays owed until one does:
  `RP_STORFAST_COMMANDS` (sitting 1d) tries the slowest timing there is.
- **`3d.tsp`** (`0x22200E80`): bits 31-29 and 28-26 look like the blend
  factors (one, zero), bit 25 is "no fog", and `0x0E80` is "always drawn, no
  depth written"; **bit 21 is not explained anywhere**. It needs one render
  with that bit clear, against the same picture, in the next 3D test image
  (`RP_TABENCH_WORDS`, sitting 1d).
