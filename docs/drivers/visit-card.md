# The drivers' tests: one for RetroPane, one for Windows Mobile

R740, R1330. Everything that can be measured, in two tests run the same day: **test 1 inside RetroPane,
test 2 under Windows Mobile**. What each one measures, and what neither can: [two-tests.md](two-tests.md). The few steps that could freeze come last, when every other result is saved. **Both sides ran on 2026-12-28: [ours](../reports/runs/2026-12-28-drivers-os-3.md), [Dell's](../reports/runs/2026-12-28-wmgroup.md), which says what is still owed of his.** Loads wait for the
owner's "ready". About an hour and ten minutes, half an hour of it with something to do.

**Before any load:** the emulator has run this very test through, the three old test files are off the SD card and this
test's own app files on it, each read back, and the user has said yes to it, the SD writes included.

## Not in it (first, so nobody looks for it)

- **The battery:** still and idle current, the lower voltage, the graphics memory asleep, the
  panel's 8 colors. The battery work has its own loads. Only Bluetooth's and Wi-Fi's own share is read here.
- **The SD card's old write order**, the one that lost data. It needs a spare card.
- **USB speed to the PC, held back:** it hung the Axim until reset on 2026-12-26 and the cause is not
  proven. It comes back with its own yes once its two new parts pass in the emulator.
- **USB devices, serial, VGA:** written for docks people have built; no run here.
- **Beaming by infrared, torn pictures, switching threads, our reading of the built-in
  flash.** Each waits for something named under "What it can't settle".
- **Dell's Wi-Fi receiving.** A guest network rightly keeps the PC from reaching the Axim. Ours is measured,
  with nothing of Dell's beside it.
- **The CF card written faster.** Only its reading is tried (step 22), so a mistake can't spoil a file.
- **The SD slot's power switched off.** It needs a spare card.
- **The clock's own error.** It learns by itself from three dockings, two days or more apart.
- **How anything looks.** The notices "Battery almost empty", "SD card ready",
  "Battery latch open" and "Hold is on" came with this code and are not yet agreed.

## Can anything go wrong?

- **Nothing in it** goes past 624 MHz or writes the built-in flash. Tests 1 and 2 change no
  voltage and put nothing to sleep.
- **The last part can freeze the Axim**, which is why it is last and watched. The light's and the infrared's
  controls are known only from Dell's code; a neighbor of the light's froze it on 2026-10-16. Each
  is changed for two seconds and put back. **The full sleep lowers the processor's voltage to
  Dell's lower one and then takes it off.** If it doesn't wake, the screen stays dark
  until the reset button is pressed. The full sleep ends in Windows Mobile, not at our loader.
- **It writes to both cards:** three files of its own, `rp-group-r.tmp` (12 MB), `rp-group-a.tmp` and `rp-group-b.tmp` (4 MB each),
  and removes them. If a file of that name is there already, nothing is written. Under Windows Mobile
  Dell's own driver writes one file, `rp-wmgroup.tmp` (4 MB, eight times), to the SD card and removes it.
- **Its SD writes have lost data once** (2026-12-28): two pieces of 64 KB in its own file never reached their place,
  and nothing said so. No other file on the card holds them (10,003 files read, 2026-12-28). The mended driver (R1344)
  is in this test and has not run on the X51v. It is proven first, in the test's own file, before any other SD round:
  one wrong byte and nothing more of the test's is written there. What that can't rule out is a piece landing in
  another file, so the files were copied off first (2026-12-28).
- **It could hang.** First runs can. Each part has a time limit, and a hang of ours
  ends in a reset. Under Windows Mobile the likeliest is step 10, Dell's video decoder.
  A hang there can end at Dell's restore prompt: **press Mail, which means No. Never press Contacts.**

## Before it

**For step 11 Windows Mobile needs a network without a password:** it can't join a secured one. If there is
none, step 11 is skipped and Dell's Wi-Fi keeps its figures of 2026-12-09.

Both cards in (**is the CF card in?**), battery over half, the headset charged, the dock's power cable in.

## Test 1: RetroPane (about 30 minutes)

Claude loads it, then says to open **Calculator**; the test is in its place.
A part that fell short says NOT QUITE: AGAIN repeats it, GO ON leaves it. If the test is
stopped halfway, its first page can start at any part.

| | The screen says | Do | Time | What it proves |
|---|---|---|---|---|
| 1 | DRIVERS TEST, "It starts by itself in 15 seconds" | Nothing, in the dock | 11 min | Quiet beeps: how soon a sound starts, then 20 seconds of sound with the processor kept busy: any gap is counted. What sound costs the processor, timed silently. The light: its lowest level and its steps. Then the screen's refresh, 2D, 3D (small triangles too), 14 rounds of the mended SD writing, both cards, and Wi-Fi joining, sending and receiving |
| 2 | TAKE IT OUT | Lift it out, lay it down, tap | 10 s | |
| 3 | PUT IT DOWN | Hands off | 5 min | What Bluetooth and Wi-Fi take from the battery |
| 4 | Three pages: a cross, HOLD STILL, DRAW CIRCLES | As each page says, with the stylus | 1 min | How exact, steady and often the pen is read |
| 5 | PRESS SLOWLY, then PRESS FAST | The middle of the D-pad, 20 times, then 40 | 30 s | No press is lost |
| 6 | HOLD SWITCH | Hold on, 20 presses, Hold off, tap | 1 min | Hold blocks the buttons |
| 7 | WIRELESS BUTTON, then IN and OUT | The side button 8 times when it says PRESS. Then the power cable back in, and in and out of the dock twice | 1.5 min | How fast both are noticed |
| 8 | A film plays, then ALL DONE | Nothing, in the dock | 1 min | What a film costs, and gaps in its sound. The film is put on the card as `rp-drivers-film/clip.wmv` first: Videos passes over `rp-wmdrivers`, where the same file lies. This step has not played a film in the emulator |

Then close it. Connect the headset (Wireless, search, connect), play one minute of a
song, and **count the skips**. Then walk away until it breaks up and **count your steps**: 5 minutes. The times are logged by themselves.

## Test 2: Windows Mobile (about 16 minutes)

Claude goes back to Windows Mobile and starts `rp-wmgroup`. Untouched for 30 seconds it does what needs nobody
(step 10, and Wi-Fi if it is joined), so that part can also run with unattended.

| | The screen says | Do | Time | What it proves |
|---|---|---|---|---|
| 10 | DRIVERS TEST | Tap ALL OF IT, in the dock, then hands off. A picture may flash up | 3 min | Dell's speed out of the built-in flash, Dell's SD writing eight times, then Dell's video decoder flat out. **The decoder is what could hang** |
| 11 | TAKE IT OUT, then DELL'S WI-FI | Wi-Fi on and joined, tap IT IS JOINED. Without an open network tap SKIP | 3 min | Dell's Wi-Fi sending, joining, and what it takes from the battery, the same hour as ours |
| 12 | HOLD SWITCH | Hold on, 20 presses, Hold off | 1 min | The same as step 6 |
| 13 | WIRELESS BUTTON, then IN and OUT | Two presses each time it says PRESS TWICE. Then in and out of the dock twice | 2 min | The same as step 7 |
| 14 | YOUR HEADSET (**done 2026-12-28, not asked again**) | Connect it in Bluetooth Manager, tap the bar four times as it says, one minute of a song. Then walk away until it breaks up, counting your steps | 5 min | Dell's search, connection and skips |

Write "all done". Claude puts Calculator back and reads both logs before the last part begins.

## Last: the ones that could freeze (about 10 minutes)

Claude loads each after the one before has gone back to the loader. If the screen freezes or stays
dark for a minute: press reset, and say which step. The rest of them then wait.
**If Dell's restore prompt comes up, press Mail, which means No. Never press Contacts.**

**"Ready" covers tests 1 and 2.** Each of these needs its own yes, by name:

| Name | The risk |
|---|---|
| Infrared off (15) | A board control known only from Dell's code, never tried by us. It could freeze: reset |
| The light (16 to 18) | The same, and a neighbor of this control froze the Axim on 2026-10-16 |
| Full sleep (21) | It slows to 91 MHz, a speed our code has never run, and the processor's voltage goes off and comes back. It may not wake: reset. When it does wake, it starts Windows Mobile, not our loader |
| New speeds (22) | The graphics chip's bus and the CF card's reads run faster than Windows Mobile's, as they did in test programs of ours in October and December, never yet inside the OS. The picture could go wrong or it could freeze: reset |

Without a yes, or with its check not passed in time, a step is left out and tests 1 and 2 go on.

| | The screen says | Do | Time | What it proves |
|---|---|---|---|---|
| 15 | The infrared part goes off for 2 seconds | Watch the screen, say 1 or 2 | 30 s | It can be switched off, to save power |
| 16 | The small notification light gets its power | Watch the small lights, say 1, 2 or 3 | 30 s | The light's power is the right control. If not, 17 and 18 are left out |
| 17 | The light shows "battery low" | Say 1, 2 or 3, and the color | 30 s | The pattern Dell uses |
| 18 | The light shows "alarm" | Say 1, 2 or 3, and the color | 30 s | The pattern Dell uses |
| 21 | Full sleep | Once it is dark, press the power button once. **Windows Mobile should start within a minute: our loader doesn't come back by itself here.** If it stays dark, press reset | 2 min | Whether it comes back from a real sleep |

## New speeds, by itself

Not part of either test. It waits until the CF card's files are copied to the PC and compared, which is done apart from
this and needs nobody.

It also needs its own yes.

| | The screen says | Do | Time | What it proves |
|---|---|---|---|---|
| 22 | Claude loads test 1 again. In Calculator, DRIVERS TEST | Within 15 seconds tap **New speeds**, in the dock, then hands off | 2 min | The graphics chip's faster bus and the CF card's faster reading, each compared with the old way, every byte. The test writes nothing to the CF card (our loader keeps its run log there, as always). The old speeds are put back |

**Not cleared yet:** 15 to 18 wait for their emulator checks. Standby (20) is the Battery work's own run, not on this card. 21 is out
until that work clears it, with the commit and hash of its image:

- **Full sleep (21) passed its own the same day,** on our model of Dell's sleep, which can't show whether
  Dell's bootloader brings the X51v back. It goes only after all four standbys woke by themselves, with
  "standby" and not "only idle" in the log.
- The older `rp-standby` and `rp-first-sleep` images are withdrawn and are never loaded. That their fault is
  gone from the new ones is not shown yet.

**The USB speed test (19) is held back.** It was asked for. On 2026-12-26 it hung until reset: it waited
for an order because Windows would not open its port. Why Windows refused is not proven, and no log
of it was kept. Since then it sends in pieces of 256 KB, and goes back to the loader by itself after 2
minutes without an order. When both have passed in the emulator it is asked for by name, with this
risk: **the cause is not proven, so it could hang again: reset.** It also waits for step 1's SD
result, because it writes one 16 MB file of its own to the SD card and removes it.

## What each fix has to show

| Fix | The line in the log | It worked if |
|---|---|---|
| Big files begin on the card's own block | `group: SD place, on an erase block` and `half a block off` | the first is faster in most rounds. If the two are alike, the cause was something else and the change comes out |
| SD writing against Dell's | `group: SD write 4096 KiB` | ours is over Dell's in the same visit, the middle of all rounds against the middle of its eight (`BENCH card_write_4m`). Dell's 1,911 was one write |
| 3D straight into the screen | `group: 3D textured` | 20 frames are quicker than Dell's in `docs/drivers/3d.toml` |
| SD writes wait for the card's answer (R1344) | `group: SD order pass`, 28 of them | all 3,584 writes right, none refused. At the rate seen before, that happens by luck about once in 180. It shows the new order holds on this card, not that the old one was the cause |
| 2,000 small triangles straight into the screen | `group: 3D small triangles` | under Dell's 30.6 ms a frame, "the picture right" |
| No gaps in a sound while busy | `sound: the chip ran dry` | 0 times; what Dell's does in the same test is not measured |
| Wi-Fi awake through a transfer | `group: wi-fi` received | over the 893 to 1,043 kbit/s of 2026-12-28; Dell's figure for receiving is not taken yet |
| Wi-Fi sending in the whole OS | the sending line's kbit/s, unanswered tries, speeds | over Dell's 2,760 kbit/s. Six rounds, by turns with the chip making room for Bluetooth and without: if the ones without are clearly faster, that mode is what held it back |
| Sound for the one speaker made once | "group: mixer" in the OS log | under Dell's 1.3% of the processor. Worked out at about 1.6%, so it may still lose |
| Wi-Fi dozing between beacons | `group: wi-fi joined and idle`, less `group: bluetooth and wi-fi off` | the joined and idle share is under Dell's |

## Beside the test, in the same visit

Only the X51v can show these, and the test doesn't:

| What | How | It is right if |
|---|---|---|
| The one-speaker sound (R740) | One listen to a song on the speaker at 5% | It sounds as before, no crackle |
| The amplifier's 5 ms wait (`sound.amp-settle`) | The first beep of step 1 | No pop before it |
| Small triangles with depth (R1338) | One Half-Life run, picture and frame times | No new holes or specks, no slower |
| The clock's learning (R1310) | Put in the dock with LegacySync running; the log's `clock: count` line | `None` today, a number after two stretches of two days |

## What it can't settle

| Left | It waits for |
|---|---|
| Our USB speed to the PC | its two new parts passing in the emulator, step 1's SD result, then its own yes |
| Battery, clocks | the battery work's own loads |
| Sleep inside RetroPane itself, woken by a key or an alarm | steps 20 and 21, then the parts still to write |
| USB devices, serial, VGA | nothing from this visit: written for docks people have built, tried by them (decided 2026-12-28; R1125, R668) |
| Threads | the build that runs old programs (R1335): our own programs start no threads and never sleep, so nothing of ours matches Dell's figure yet |
| Our flash reading | a clearance for `rp-flashlook`; Dell's side is measured here |
| Torn pictures | a safe way to read them; the last one froze the X51v |
| Beaming by infrared | a second device to beam to |
| The clock's drift | days of use with three dockings (R1310) |
| Four copied waits | a small unattended program, not written yet (R1336) |
