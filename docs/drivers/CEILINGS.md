# What the hardware allows, and how much of it each driver reaches

Dell's figure is the floor. This page holds the other end: what the chip itself could give, worked out or measured, and
our share of it. Decided 2026-12-31, after the film decoder was found built to be right and then only trimmed until it
played: every driver that stopped at "ahead of Dell's", or before any figure, is on the list below and is reworked.

**How each is reworked (rule 0):** the limit is worked out first (bus clock, bytes, instructions, the slowest part);
then where ours loses against it, by counting on the X51v or in the timing model; then a design for this hardware; then
the same test as Dell's. A driver is done when what is left has a named cause that isn't ours.

"Limit" is **worked out** unless a run is named: a share against it is a guide for where to look, not a result.

## Stopped too early, by what is to be gained

| | Driver | Limit | Ours now | Why it was left short | The rework |
|---|---|---|---|---|---|
| 1 | **Film decoder** | some 5 ms a picture, 200 a second (timing model of the X51v's processor, the decoder alone) | 13.0 ms a picture in the whole system, 76 a second against Dell's 84 (X51v, 2026-12-31; some 19 ms before) | made right after an open decoder's plan, then trimmed until films played | working memory and hot code on the chip's own memory, pixels asked for before they are needed, finished rows sent without copies: a third won; next what the 13 ms wait for, by the processor's counters |
| 2 | **Wi-Fi: sending and receiving** | about 6 Mbit/s of UDP at 802.11b's 11 Mbit/s | 1.8 to 1.9 Mbit/s in the whole system, 3.5 in a small image | the small image's figure was taken as the driver's | find what the system adds between the two; frames in batches, fewer wakes |
| 3 | **Wi-Fi at rest** | near the same Axim with Wi-Fi off, plus a wake each beacon | 383 mA against Dell's 350, power save off | power save was built, its setting left off, never measured beside Dell's | measured with power save on; the beacon filter narrowed as the chip allows |
| 4 | **Sound's cost** | under 1 % for one stereo stream (16-bit samples copied once, by DMA) | the mixer 1.10 %, the whole of playing a song 3.98 % (5.79 that afternoon) | only the mixer's own time was looked at | card reads that rest while the DMA works (built 2026-12-31, R1507, owed on the X51v: some 2 of the 5.8 %); the loop asleep 250 ms at a time under a song instead of 50, the ring filled whole at once (built the same day, R1509, owed on the X51v); a headset next (R1510) |
| 5 | **Thread switch** | some 2.5 us with half its 2,045 instructions, most of them bookkeeping | 4,771 ns against Dell's 5,293 (9.9 % less; the record calls a win past 10 %) | a few cuts, each aimed at Dell's figure | no memory is waited for, so the path itself is cut by half, not by lines |
| 6 | **USB to the PC** | 1,188 KB/s (19 packets of 64 bytes a millisecond) | 1,088 out and 1,072 in by the X51v's clock, the bytes not yet proven right | no figure at all until 2026-12-31 | the fault with wrong bytes first; then the last 8 % |
| 7 | **Touch while dragging** | some 500 a second: a settled reading takes 1.98 ms of the converter's clock | 196 a second against Dell's 225, and 2 ms of the processor each | sampled on a timer, 5 ms apart, the processor clocking every byte | built 2026-12-31: the port reads by itself by DMA, 333 a second and next to nothing of the processor; owed on the X51v (R1355) |
| 8 | **CompactFlash inside the system** | the driver's own 2,962 KB/s is by DMA; the bus allows more | the system still reads by the processor at every card's slowest timing | the fast way waits for its first run in the system | run it, then the card's own timing |
| 9 | **Bluetooth at rest** | the radio asleep between its listens | never tells the radio it may sleep | written on a test branch, never run | run it with the battery visit |
| 10 | **2D drawing** | the 2700G's memory, some 190 MB/s | at Windows Mobile's own clock 4 to 5 % behind Dell's; ahead only by our faster clock | ahead was enough | find the 4 % |
| 11 | **Flash reading** | the chip's burst reads | no figure | its test needs commands written to the chip, not cleared | stays until that is decided |
| 12 | **The whole device idle** | not known part by part | 197 mA against 196; still and dark 47 against 47 | savings were added until level | a budget by part, the largest first |

## Near their limit, or with little to gain

| Driver | Limit | Ours |
|---|---|---|
| SD card | 9,750 KB/s on the wires (4 bits at 19.5 MHz) | 7,960 reading (82 %), 6,548 writing (67 %, the card's own busy time in it) |
| CompactFlash writing | the card's own | 3,473 KB/s, Dell's 195 |
| Screen refresh | the panel's | 60.35 Hz, Dell's 56.5 |
| Backlight | the lamp's floor | 0.17 of Dell's dimmest, 94 levels against 8 |
| Board chip | the bus | 260 ns, Dell's 327: the bus's shortest cycle still to be worked out |
| Buttons | the switch's own bounce | 0.556 ms, Dell's 44.3 |
| Timed sleeps | the timer | 30 us late at worst, Dell's 1,880 |
| Sound's start | codec and amplifier, about 85 ms | 91 ms, Dell's 161 |

## No figure yet, and why

Lights, notices, the radios' button, infrared, USB devices, the serial port, VGA out, the clock's drift, Bluetooth's
range and joins, Wi-Fi's receiving and joining: each needs a person, a second device or days. Their code gets the same
reading for waste meanwhile; no claim is made for any of them.
