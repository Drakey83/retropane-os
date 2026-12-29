# rp-wmdrivers under Windows Mobile, 2026-12-25: Dell's sound, video, touch and button drivers

- **Unit:** the X51v, Windows Mobile, `rp-wmdrivers.exe` built at `c7a62eee7` (sha256 `5e37841c...`), after a fresh alignment, in the dock; the coordinator session's run on the ready. The device's own clock said 2005-07-01.
- **Log:** `local/rp-wm-drivers-20261225.txt` (the PC's copy, whole); below, all of it.
- **Not measured:** USB. `rapi-speed.ps1` got no answer in 15 s. Read on the PC afterwards: the Axim arrived as Windows Mobile's network adapter at 21:56:07, the PC took the address 169.254.2.2 from it at 21:56:18, and at 21:56:36 Device Center logged that the device "is unable to make a network connection to the desktop". Its two services were running and listening on port 990, its firewall rules on. So the USB driver and the network came up and the ActiveSync session over them didn't; why isn't known (the same event is logged 8 times since 2026-12-11). Seeing which side gives up needs the Axim in Windows Mobile.
- **Not to be used:** `button_misses`. The program saw exactly two key messages for each press the controller saw (11 and 22, 22 and 44). Dell's `keybddr.dll` (`0x22086EC`) turns this one key, code `0x86`, into several key codes sent together, and the program counted each. So Dell lost none of 22 (or of the 11 slow ones). No figure is recorded: the user made 11 and 22 presses, not 20 and 40, because the double count ended both parts early. The program now counts one key and logs the others, not run yet.
- **`touch_jitter 0 px` is not a measurement:** one report came in 3 s, so there was no step to take. It says only that Windows Mobile sends no moves while the pen is held still.
- **`sound_underrun_flag` is not a count:** the flag stays set once raised.
- **`button_delay` holds both messages of each press,** each timed from its own press (`since` takes the last edge before the message, and presses were about a second apart). The first of the two is what counts, so the true median may be up to 3 ms lower (the least was 43.4 ms). 11 presses.

```
# rp-wmdrivers run 2005-07-01 00:04:02
INFO clocks CCCR 02000310 CKEN 00d91aa3
INFO first_sound_1 167051 us
INFO first_sound_2 159015 us
INFO first_sound_3 161016 us
BENCH first_sound 161016 us
INFO next_sound_1 10055 us
INFO next_sound_2 9025 us
INFO next_sound_3 9023 us
INFO next_sound_4 9021 us
INFO next_sound_5 7776 us
BENCH next_sound 9023 us
BENCH sound_gaps 0 in 20 s
INFO sound_underrun_flag 9876 ms, ended 11 ms after its length
BENCH sound_cpu 1.3 %
INFO sound_cpu_counts quiet 596706 playing 588356
BENCH video_cpu 81 %
INFO video_cpu_counts quiet 599141 playing 111417 in 10 s
INFO cross_1 at 48,64 held 56,68 after 32865 us
INFO cross_2 at 432,64 held 425,65 after 47927 us
INFO cross_3 at 48,576 held 45,577 after 35915 us
INFO cross_4 at 432,576 held 430,573 after 66673 us
INFO cross_5 at 240,320 held 235,319 after 44608 us
INFO cross_6 at 48,64 held 58,70 after 45717 us
INFO cross_7 at 432,64 held 429,60 after 47345 us
INFO cross_8 at 48,576 held 45,580 after 47963 us
INFO cross_9 at 432,576 held 428,575 after 63770 us
INFO cross_10 at 240,320 held 239,320 after 35710 us
BENCH touch_delay 47345 us
INFO touch_delay_range least 32865 p90 63770 most 66673 of 10
BENCH touch_miss 5 px
INFO touch_miss_range least 1 p90 8 most 11 of 10
INFO touch_hold 1 reports in 3 s
BENCH touch_jitter 0 px
BENCH touch_rate 234 per second
BENCH button_delay 46478 us
INFO button_delay_range least 43353 p90 47014 most 50602 of 22
INFO button_slow controller 11 program 22
BENCH button_misses 22 presses
INFO button_fast controller 22 program 44
# done
```

## Correction, the same evening: the part is unproven

The user on touch, buttons and leaving early. The test didn't explain itself,
so touch_delay, touch_miss, touch_rate, touch_jitter, button_delay and the
presses above are not used as Dell's figures; run 1b takes them again. Sound
and film ran by themselves and stand.

USB: "only the ActiveSync session failed" isn't shown. The coordinator read in
Windows' own record that the Axim left USB at 22:09:57, before the PC asked at
22:11:00: nothing was there to answer.
