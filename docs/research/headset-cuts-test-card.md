# Test card: headset sound without a cut (X51v)

For R850, R909, R916, R866, R937, R673, R699, R729, R949, R1200, R1201.
About 14 minutes. Runs only through the kit's coordinating session, on the
ready, in a kit built from a commit that holds this file.

**Before:** SD card in, the Astro A50 and the PS4 controller already paired,
Wi-Fi on and joined, LegacySync running for Spotify. The OS's volume at 5%,
kept there (the A50's own wheel moves it: leave it alone). The kit's
Half-Life starts at `+volume 0.05`.

## A. Music, Wi-Fi on

1. Controller off. A card song to the A50 for 2 minutes. During it open and
   close Contacts, then Music, twice each.
2. Spotify for 2 minutes, one app opened and closed.
3. A radio station for 2 minutes.
4. Turn the controller on. The same card song for 2 minutes, moving a stick
   now and then; one app opened and closed.
5. Turn the A50 off and on again. When it is back, the card song for 1 minute.

## B. Half-Life, headset

6. Controller off: start Half-Life, load a map, play 2 minutes, go through
   one level change.
7. Leave the game, turn the controller on, and the same again for 2 minutes.

The user only listens. If the user hears a cut, the time on the clock is
enough.

## What the log must show

| | Line | Passes |
|---|---|---|
| Cuts and the longest gap, music | `music: song N's cuts at the headset:` and `music: cuts so far:` | 0 cuts by the air and 0 by nobody sent, every song. "No sound ready" 0 for the card song and Spotify; a station's may be the station's own, its time then checked against the Wi-Fi lines |
| The short gaps, music | `music: every gap in 10 s, the short ones too:` | 0 by the air and by nobody sent; a station: at most one or two for want of sound, and its ms in hand not near 0. The same line says docked or not, the light, Wi-Fi's channel and the headset's channel count (R1207) |
| Level sent at, music | `at volume V, bitpool B` on the same line | V is 5; B is 17 or more in steps 1 to 3, 15 or more in 4 and 5 |
| The controller's air | `bluetooth: the controller beside the music:` | in step 4, 1 piece a report (R1200: taken) or every 62 ms (refused) |
| The start's measure | `bluetooth: the headset measured at the start:` | recorded; 49.2 pieces a second or more |
| Cuts and the longest gap, game | `sound: the headset's cuts:` | 0 by the air. "No sound ready" or "nobody sent": one for each level load, none in play |
| Dropped and dry, game | `sound: to the headset:` and `sound: the mixer woke` | 0 dropped (0248: 5); late and dry no longer mean silence sent, compare only |
| Level sent at, game | `runner: the command line` and `bitpool B now (lowest)` | `+volume 0.05`; B is 15 or more |
| Frame times | `rp-note: frame rate:` and `rp-frametime:` | step 7's against step 6's on the same map; frames slower than 33.3 ms listed, map loads left out |
| What the sound costs the CPU | `sound: R731 the headset's cost:` | no more than today-0248's 134 ms the encoder and 21 ms the radio, each second |

Any cut in the log is a fail, with its cause named by the line itself. **Fixed
means:** all of the above, and the decision is the user heard no cut.

## His run list (about 16 minutes, one sitting)

| | He does | Minutes |
|---|---|---|
| 1 | A card song to the A50; opens and closes Contacts and Music twice | 2 |
| 2 | Spotify; opens and closes one app | 2 |
| 3 | A radio station: 2 minutes in the dock, then the same one 2 minutes out of it (R1207) | 4 |
| 4 | PS4 controller on; the card song, a stick moved now and then; one app opened | 2 |
| 5 | A50 off and on; the card song when it is back | 1 |
| 6 | Controller off; Half-Life, one level change | 2 and the load |
| 7 | Controller on; Half-Life the same way | 2 and the load |

A cut the user hears: the time on the clock. The log says the rest.

## What the emulator's five runs can show, and what only the X51v can

Read from the checks' code (2026-12-26), not from runs with the change taken
out.

| Run | Would it fail without this work? |
|---|---|
| `emu-today-hs-sound` | Now yes. Until 2026-12-26 no: it read only how far behind the song got. It now also wants the song's own count: no cut with the sound thread, and without it the 2 s hold as one cut that nobody sent for, not the radio's |
| `emu-today-btpad` | No. It shows the changed controller code still takes all 51 reports; its controller asks for nothing beside music |
| `emu-today-two-links` | No. It shows a headset and a controller still stay connected together |
| `emu-radio` | No. It plays to the speaker: it shows the radio and Spotify changes broke nothing there |
| `emu-xash` | No. It has no headset, controller or game files: it shows the game's code still starts. `emu-game --xash --headset` is the run that sends the game's sound to a headset, and it now prints the game's cuts |

Only the X51v can show these, for the reason given:

| | Why not the emulator |
|---|---|
| Cuts with Wi-Fi on (steps 1 to 3) | its Wi-Fi and Bluetooth don't share a 2.4 GHz band, so neither ever delays the other |
| The controller's air (step 4) and three-slot packets (R1200) | its radio has no air time to run out of |
| The slow rhythm after a reconnect (step 5, R1201) | cause unknown, seen only in the X51v's logs |
| Half-Life's cuts and frame times (steps 6 and 7) | its speed is the PC's, so slow frames there are not the X51v's |
| What the encoder costs, and the 17 ms to 5 ms estimate for the frame after a slow one | the same |
| That the A50 plays it without a cut | nobody hears the emulator's headset |
