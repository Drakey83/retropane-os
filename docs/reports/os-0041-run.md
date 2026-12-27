# Kit os-0041 on the X51v, 2026-12-17: the findings against the card log

Card log `rplog/os-0041-0001.txt` (1,377,933 bytes, 12,286 lines, about 92
minutes). Fetch it with `cargo xtask cardlog os-0041`, not `rp-today`. The
log filled before the run ended: the Wi-Fi light's pin wrote 94 lines, one
every 500 ms, and that line is to go.

| What testing showed | What the log shows |
|---|---|
| The Music card force-closes while an album plays | Six app faults, all one: `DataAbort at Pages + 0x30cbe`, each right after a CARDPLAY / CARDLIB answer from the card files (lines 979, 1033, 1934, 2399, 8739, 11555). One bug in the Today pages' Music card reading that answer. |
| A50 refused a couple of times, then suddenly synced | Pair 3 (A50) refused 5 times with "the radio refused the page" (lines 1356-1383), then 5 times "no such device in the search" after a power cycle (stale search index). It took at 5,261 s: paired, connected, Streaming. Earlier, a pair to another device (BD:83:…, the Pixoo-Max) had "no audio sink in its records". |
| Headset never connected for sound (most of the run) | True until 5,261 s: at start the bonded A50 "didn't answer (off, or out of range)" (54 s), and no connect was tried again until the user paired by hand. |
| Sound badly broken, as at the lowest setting | The A2DP stream: "found the radio full" 579 times in 9 s (2,257 by 19 s), 300-700 ms behind, the radio's buffers 1 free, and the adaptive bitpool fell from 28 to **2**, its floor. Wi-Fi was on, channel 11, combo mode on. The radio isn't draining fast enough; the cause (coexistence or flow credits) is to be proven. |
| Spotify: SPEAKER, PC plays it too | Spotify's stream is song 255 at 48 kHz, "to the speaker" (line 2599): it did play on the X51v's own speaker at the 5% level while the PC played aloud. No Spotify-specific lines at all (rate, cover, length): logging to add. |
| Wi-Fi didn't reconnect by itself | Wi-Fi is off at start ("wifi false") and isn't powered until the user turns it on (1,317 s). Each time it is turned on it rejoins the known network by WPA3 by itself within a second. So: the on/off state isn't kept across the start. |
| LegacySync not connected over Wi-Fi | The organizer's connection does open over Wi-Fi within about 1 s of each join (lines 1619, 3584, 3634, 7938), then lets go after 12-130 s and isn't reopened while Wi-Fi stays up (e.g. 1,450 s, 3,139 s, 3,453 s), with power save toggling around it. |
| Keyboard close does nothing | Six times "keyboard: DONE to Music … (the program said nothing)": Music ignores the keyboard's Done. |
| Presses read as swipes | The pen's spread check (R813) says. Touch answers: median 36.8 ms, and one wait of 93 s. |
| Holes in the glass while scrolling; Gallery's videos broken | Not in the log's lines; to reproduce on the host (R840, R842). |
| Motion | FAIL: finger 55 of 55 moves under 60 fps (median 39.5, slowest 10.7); opening 20 of 61 under 30; animation 2 of 2 under 30. Verdict partial (log full). |
