# Drivers' visit 1, 2026-12-26: sound's copied values, torn pictures, a film's own speed

- **Unit:** the X51v at our loader, in the dock, 10:38 to 10:42 AM; the coordinator session's runs. Every program went home by itself.
- **Images (sha256):** `rp-tone` with `RP_TONE_COPIED` `1405af76...`, `rp-mbx` with `RP_MBX_SCROLL` `28f48902...`, `rp-film` with `RP_FILM=clip` `2f70f4f7...` (built from `212b0d605`).
- **Logs, whole:** `local/rp-tone-copied-20261226.txt`, `local/rp-mbx-scroll-20261226.txt`, `local/rp-film-clip-20261226.txt`; their lines are below.

| Question | Found | What it proves |
|---|---|---|
| Does the codec need Dell's 1 ms of clock before its first word? | no: 3 of 3 at once, no word refused, at 1,000, 100, 20 and 0 us | **beaten:** the wait is gone from the OS |
| Which microphone boost is best? | the note 0.14, 0.21, 0.39 and 0.22 of the hiss, one turn each | **not enough.** Dell's +29 dB stays owed |
| Torn pictures in a 5 s full-screen scroll | 0 of 302 refreshes at each clock | ours tears none; Windows Mobile's side has no safe test, so not "ahead" |
| Pictures a second, nothing pacing them | 900 of 900 the PC's, 4,097 us each: 244 a second | ours only; Dell's comes with `rp-wmrest` (visit 2), and ours leaves out the time to put a picture on the screen |
| The processor's share playing the clip | 13.8% of 624 MHz, 900 of 900 shown, worst 1,601 us late | far under Dell's 81%, but `rp-film` is a test program without the OS round it: **not booked**, kit 22 gives the OS's own |
| The day clock's trim | `RTTR` 0x80007FFF: the plain divide by 32,768, no trim, and its lock bit set | nobody has trimmed this clock; ours can only be corrected in software |

- **The microphone.** The hiss rose more slowly than the note up to +20 dB and faster above it, which hints that +29 dB is past the best. *Corrected the same day:* the first reading here was "the note stayed under the hiss, so nothing". But the note is picked out by its own pitch, which reaches to about a hundredth of the hiss, and its heights (0.7, 3.9, 9.0, 25.9) climb about in the boosts' own steps (5.6, 2.3 and 2.9 times; the chip's are 4.5, 2.2 and 2.8): it was most likely heard. What jumped is the hiss (5.0, 18.2, 22.9, 116.0), taken once a boost with the room's rumble in it. So the next version (`RP_TONE_MIC`) gives the four boosts five turns of 2 s each (10 s a boost) and judges by the middle one, takes the hiss without what lies below a voice, and listens for the note's pitch in the quiet too, which says whether the note was heard. No louder than 5%.
- **`0 of 4 plays as they must be`** is expected: the clip has no sound track and the check asks for one. Every picture was right.
- **The plane switched on.** Set up twice or between, 480 x 640 came on clean 20 times of 20; by a register list, 16 of 20 showed one refresh that was neither picture. The OS doesn't use the list for it.
- **A smaller film's first refresh.** At 240 x 320, scaled up, the refresh the plane comes on in shows neither the settled picture nor the one before, 20 of 20, set up twice or between; from the next refresh on it is right. One sixtieth of a second, cause not looked for yet.

## The second half, 10:43 to 10:47 AM: the scaler, the cards, 3D

- **Images (sha256):** `rp-blend` with `RP_BLEND_SIGS=C` `b99befcd...`, `rp-storfast` with parts and commands `6784eb3d...` (`e4dc6efe7`), `rp-tabench` direct with words `ae70421c...` (`8ddd930a6`).
- **Logs, whole:** `local/rp-blend-phase-20261226.txt`, `local/rp-storfast-parts-20261226.txt`, `local/rp-tabench-direct-20261226.txt`.

| Question | Found | What it proves |
|---|---|---|
| 3D, a textured frame drawn straight into the screen | 16,046 us at the OS's clock, 19,255 at Windows Mobile's; Dell's 24,696. The picture right, 5 of 5 watched frames shown whole | **the way to beat Dell's works.** The OS's driver still copies (32,864 us): not booked until it draws this way |
| 3D, the 2,000 big triangles | 975,716 us; covered ones dropped by depth 975,713; Dell's 486,081 | **still behind,** and depth saves nothing. Whether Dell's drew them all is visit 2's question |
| 3D, 2,000 small triangles (a game's size) | fed in 7.2 ms and drawn in 8.7 | many triangles aren't the slow part, big overlapping ones are |
| Dell's unexplained 3D words, 60 tries | the texture word's bit 21, 0x848, 0x854, 0x858 and 0x85C bits 5 and 18: same picture, same time. 0x85C bits 0 and 6: without them tiny triangles light 1,387 pixels instead of 1,284, at the same speed | no value is faster than Dell's |
| The scaler's three values from Linux | **nothing: the test was broken** | below |
| Where an SD write's time goes | below | the card's own pauses, not the search (3 ms) |
| CF commands at three timings | 0 of 120,000 bytes wrong at each; one sector 511, 221 and 180 us | the card's own timing is good for commands too, 19% quicker than Windows Mobile's |

- **`rp-tabench` ended with FAIL, 13 of 14.** The wrong one: small smooth-shaded triangles at Half-Life's clock (125.67 / 1). **Why is not known.** *Corrected the same day:* this line first said the chip is known to shade wrongly at every undivided clock. That is not proven for this picture: ADR-0035's later runs had 16-bit smooth shading right up to 133.25 / 1 with the screen in the safe region, as it was here, and the big smooth-shaded triangles of this very run came right. The log holds one checksum, of the last of 20 frames, and three things had changed together (the place, the clock, and the CPU clearing the next frame's lists in the 2700G's memory while it drew), so drawn wrong, read wrong and "wrong place" all fit it. `RP_TABENCH_SPOT` asks them one at a time (docs/drivers/test-cards.md), with textured, shaded triangles too: what Half-Life draws.
- **Which tiny-triangle picture is right, 1,284 pixels or 1,387, is not known either.** Worked out on the PC from the same 2,000 triangles, a pixel lit where its centre is inside gives 1,327 to 1,374 by the rule for edges, and other sampling places 1,246 to 1,450. Seven of them give exactly 1,387, but none of the rules tried gives Dell's checksum, so the counts settle nothing. If 1,387 is right, Dell's two bits drop small pixels that should show. The next run names each of the 103 pixels.
- **The scaler test's holes never opened.** It opens a one-pixel hole, reads the display's checksum and closes the hole. Nothing in the program reads the hole, so the compiler dropped the opening write; the machine code shows the closing one alone. All 416 readings are the same value. The emulator can't show it (its checksum reads 0), and I hadn't said so on the card. Fixed in the one function every such test reads through, the machine code checked: open, look, close. To be run again.

**An SD write's parts** (five 4 MB files, KiB/s; "again" is the same blocks written a second time):

| File | Command | Fresh | Again | Slowest command, fresh | Closing |
|---|---|---|---|---|---|
| a | 64 KiB | 1,545 | 1,638 | 102 ms | 174 ms |
| b | 64 KiB | 2,086 | 1,593 | 108 ms | 201 ms |
| c | 256 KiB | 2,520 | 2,078 | 257 ms | 224 ms |
| d | 1 MiB | 1,204 | 2,357 | 1,219 ms | 246 ms |
| e | 64 KiB | 967 | 4,093 | 89 ms | 277 ms |

- The same 64 KiB command takes 11 ms at best and 102 to 108 ms at worst: the card stops to tidy itself. The same size gave 967 to 4,093 KiB/s, so neither a larger command nor blocks written before is the cure by itself.
- Closing a file costs 174 to 277 ms, 6 to 12% on top of 4 MB: ours to shorten.
- Every file read back right, 0 blocks differing, and all five were removed.

## rp-tone

```
[loader: image intact after the cache flush]
[loader: card log tone-copied-0001 in rplog/ on the SD and CF cards]
RetroPane 26 tone
CPLD found: 14=0008 1C=000C
found: GPIO117 fn 1 out, GPIO118 fn 1 out, GPIO82 fn 0 out
I2S running before the codec (SYSCLK on GPIO113)
  bus idle, before any transfer: SCL 1 SDA 1 (IBMR 3), ICR 60, ISR 0
  CKEN 01d95f63 (I2C clock bit 14: 1)
  traced start (ICR/ISR): 69/4 61/446 60/446 60/442
  bus after the traced start: SCL 1 SDA 1 (IBMR 3), ICR 60, ISR 2
controller check, gate closed, no power: no acknowledge in 120 us
  bus after: SCL 1 SDA 1 (IBMR 3), ICR 60, ISR 2
controller check, gate open, no power: ACK in 308 us
  bus after: SCL 1 SDA 1 (IBMR 3), ICR 62, ISR 0
codec power on (CPLD 1C bit 1)
headphones out (GPIO83 0; GPIO96 1)
  bus codec powered: SCL 1 SDA 1 (IBMR 3), ICR 62, ISR 0
probe standard, as run 2 (1 ms after power):
  0x1a: ACK in 304 us
  bus after: SCL 1 SDA 1 (IBMR 3), ICR 62, ISR 0
  0x1b: no acknowledge in 120 us
  bus after: SCL 1 SDA 1 (IBMR 3), ICR 60, ISR 2
probe fast mode (3 ms after power):
  0x1a: ACK in 92 us
  bus after: SCL 1 SDA 1 (IBMR 3), ICR 8062, ISR 0
  0x1b: no acknowledge in 36 us
  bus after: SCL 1 SDA 1 (IBMR 3), ICR 8060, ISR 2
probe standard, 300 ms after power (300 ms after power):
  0x1a: ACK in 304 us
  bus after: SCL 1 SDA 1 (IBMR 3), ICR 62, ISR 0
  0x1b: no acknowledge in 120 us
  bus after: SCL 1 SDA 1 (IBMR 3), ICR 60, ISR 2
probe fast, 300 ms after power (696 ms after power):
  0x1a: ACK in 92 us
  bus after: SCL 1 SDA 1 (IBMR 3), ICR 8062, ISR 0
  0x1b: no acknowledge in 36 us
  bus after: SCL 1 SDA 1 (IBMR 3), ICR 8060, ISR 2
codec at 0x1a
speaker amplifier on (CPLD 14 bit 1)
TWO SOUND CHECKS, ABOUT 30 S. NOTHING TO DO
speaker amplifier off (headphones)
clock 1000 us before the first word: 3 of 3 answered at once, 0 words refused, the set-up taken 3 of 3
clock 100 us before the first word: 3 of 3 answered at once, 0 words refused, the set-up taken 3 of 3
clock 20 us before the first word: 3 of 3 answered at once, 0 words refused, the set-up taken 3 of 3
clock 0 us before the first word: 3 of 3 answered at once, 0 words refused, the set-up taken 3 of 3
speaker amplifier on (CPLD 14 bit 1)
boost +0 dB: note 0.7, hiss 5.0, note over hiss 14 hundredths, loudest 16 of 32768, 24000 and 24000 samples, set true
boost +13 dB: note 3.9, hiss 18.2, note over hiss 21 hundredths, loudest 36 of 32768, 24000 and 24000 samples, set true
boost +20 dB: note 9.0, hiss 22.9, note over hiss 39 hundredths, loudest 163 of 32768, 24000 and 24000 samples, set true
boost +29 dB: note 25.9, hiss 116.0, note over hiss 22 hundredths, loudest 313 of 32768, 24000 and 24000 samples, set true
SOUND CHECKS DONE
speaker amplifier put back off
codec power put back off
RETROPANE-TONE-OK
stack: deepest 1392 of 16384 bytes
[card log closed: the run returned; 32 sector writes before this line, 0 refused, slowest 10812 us, 0 bytes dropped]
```

## rp-mbx

```
[loader: image intact after the cache flush]
[loader: card log mbx-scroll-0001 in rplog/ on the SD and CF cards]
MBX ID 0xf00
  = 0x01020000
status 0x12c
  = 0x00000448 (2040 bytes free)
reset: 0x080 = 0x111, 0x130 masked, 0x080 = 0, 0x134 = 0xffff
  status 0x00000000 (2040 bytes free)
TEARS 0 torn of 302 refreshes, 302 pictures shown in 5008 ms, 0 refreshes not looked at, the checksums all different at Windows Mobile's clock
TEARS 0 torn of 302 refreshes, 302 pictures shown in 5006 ms, 0 refreshes not looked at, the checksums all different at the OS's clock
RETROPANE-MBX-2D: scroll done
stack: deepest 1016 of 16384 bytes
[card log closed: the run returned; 6 sector writes before this line, 0 refused, slowest 10812 us, 0 bytes dropped]
```

## rp-film

```
[loader: image intact after the cache flush]
[loader: card log film-clip-0001 in rplog/ on the SD and CF cards]
RP-FILM: 1 films; the 2700G draws
CLOCK: trim RTTR 0x80007fff
CPU: 623973 kHz
board: codec power on
board: jack read 82 ms after power: GPIO83 0
board: speaker amplifier on
SOUND: up, to the speaker, level 5
FILM clip-mute.avi: 2076516 bytes
EVERY clip-mute.avi: 900 of 900 pictures the PC's, 900 drawn, in order true, 3687590 us in all without the sums (4097 us each); Counts { drawn: 900, shown: 900, passed: 0, unseen: 0, jumped: 0, faults: 0, concealed: 0, waited: 1356708 }
PLAYED clip-mute.avi Right scaled: Counts { drawn: 900, shown: 900, passed: 0, unseen: 0, jumped: 0, faults: 0, concealed: 0, waited: 1411648 }; 30051623 us of wall, the film at 30000185 of 30033333
  late: 125 us on average, 1601 at worst, 0 of 900 by more than a refresh; the sound read 0 times, at most 0 us from the clock, dry 0 so far
  CPU 13.8 %, 1.4 % of it only waiting for the decoder: pictures 12.1, sound 0.0, mixer 1.2, reading 0.1, showing 0.1; the longest picture 9701 us, sound frame 0 us
  the plane: 898 lists taken, the slowest after 16704 us, 0 not as sent; under- and overruns 0x0 seen 0 times, 0 to 0 us; the plane on at 80612 us
PLAYED clip-mute.avi Upright: Counts { drawn: 900, shown: 900, passed: 0, unseen: 0, jumped: 0, faults: 0, concealed: 0, waited: 1630772 }; 30041935 us of wall, the film at 30000124 of 30033333
  late: 127 us on average, 1646 at worst, 0 of 900 by more than a refresh; the sound read 0 times, at most 0 us from the clock, dry 0 so far
  CPU 13.8 %, 1.6 % of it only waiting for the decoder: pictures 12.1, sound 0.0, mixer 1.2, reading 0.1, showing 0.1; the longest picture 9192 us, sound frame 0 us
  the plane: 898 lists taken, the slowest after 16769 us, 0 not as sent; under- and overruns 0x0 seen 0 times, 0 to 0 us; the plane on at 64216 us
  HELD UP at 7508533: in time again at 7678009: 2 drawn, 2 shown, 0 passed over, 3 not shown, 0 jumped
  HELD UP at 15016670: in time again at 16075426: 30 drawn, 14 shown, 0 passed over, 18 not shown, 0 jumped
HELD-UP clip-mute.avi Left scaled: Counts { drawn: 900, shown: 879, passed: 0, unseen: 21, jumped: 0, faults: 0, concealed: 0, waited: 1429927 }; 30043603 us of wall, the film at 30000124 of 30033333
  late: 5132 us on average, 787559 at worst, 11 of 879 by more than a refresh; the sound read 0 times, at most 0 us from the clock, dry 0 so far
  CPU 13.9 %, 1.4 % of it only waiting for the decoder: pictures 12.2, sound 0.0, mixer 1.2, reading 0.1, showing 0.1; the longest picture 9702 us, sound frame 0 us
  the plane: 877 lists taken, the slowest after 166328 us, 0 not as sent; under- and overruns 0x0 seen 0 times, 0 to 0 us; the plane on at 64174 us
  SOUGHT 18770833 us from the key picture at 18033333: picture 18766666 up after 129459 us
  SOUGHT 3754166 us from the key picture at 3033333: picture 3733333 up after 87030 us
  SOUGHT 13139583 us from the key picture at 12033333: picture 13133333 up after 145677 us
  SOUGHT 28156249 us from the key picture at 27033333: picture 28133333 up after 129882 us
SEEKS clip-mute.avi Right scaled: Counts { drawn: 518, shown: 397, passed: 0, unseen: 0, jumped: 0, faults: 0, concealed: 0, waited: 822006 }; 13649913 us of wall, the film at 30000054 of 30033333
  late: 129 us on average, 1433 at worst, 0 of 393 by more than a refresh; the sound read 0 times, at most 0 us from the clock, dry 0 so far
  CPU 17.2 %, 1.8 % of it only waiting for the decoder: pictures 15.1, sound 0.0, mixer 1.2, reading 0.4, showing 0.2; the longest picture 8508 us, sound frame 0 us
  the plane: 395 lists taken, the slowest after 16672 us, 0 not as sent; under- and overruns 0x0 seen 0 times, 0 to 0 us; the plane on at 129483 us
SWITCH TEST 480 x 640: signatures, two refreshes each: as found [57e9e934, 57e9e934], on [40e723d4, 40e723d4], hidden [57e9e934, 57e9e934]
SWITCHED Twice, 480 x 640, 20 times, [on, hidden, as found, zero, none of them] by refresh: [[0, 20, 0, 0, 0], [20, 0, 0, 0, 0], [20, 0, 0, 0, 0], [20, 0, 0, 0, 0]]; the first time's [57e9e934, 40e723d4, 40e723d4, 40e723d4]; flagged by the set-up 0 (0x0), after it 0 (0x0); set up by lines 0 to 644; switched off: [[0, 20, 0, 0, 0], [0, 20, 0, 0, 0]]
SWITCHED Between, 480 x 640, 20 times, [on, hidden, as found, zero, none of them] by refresh: [[20, 0, 0, 0, 0], [20, 0, 0, 0, 0], [20, 0, 0, 0, 0], [20, 0, 0, 0, 0]]; the first time's [40e723d4, 40e723d4, 40e723d4, 40e723d4]; flagged by the set-up 0 (0x0), after it 0 (0x0); set up by lines 0 to 644; switched off: [[0, 20, 0, 0, 0], [0, 20, 0, 0, 0]]
SWITCHED List, 480 x 640, 20 times, [on, hidden, as found, zero, none of them] by refresh: [[0, 20, 0, 0, 0], [1, 0, 0, 3, 16], [20, 0, 0, 0, 0], [20, 0, 0, 0, 0]]; the first time's [57e9e934, 40e723d4, 40e723d4, 40e723d4]; flagged by the set-up 0 (0x0), after it 3 (0x20000); set up by lines 3 to 3; switched off: [[0, 20, 0, 0, 0], [0, 20, 0, 0, 0]]
SWITCHED Never, 480 x 640, 20 times, [on, hidden, as found, zero, none of them] by refresh: [[0, 20, 0, 0, 0], [0, 20, 0, 0, 0], [0, 20, 0, 0, 0], [0, 20, 0, 0, 0]]; the first time's [57e9e934, 57e9e934, 57e9e934, 57e9e934]; flagged by the set-up 0 (0x0), after it 0 (0x0); set up by lines 3 to 3; switched off: [[0, 20, 0, 0, 0], [0, 20, 0, 0, 0]]
SWITCHED Middle, 480 x 640, 20 times, [on, hidden, as found, zero, none of them] by refresh: [[0, 0, 0, 0, 20], [20, 0, 0, 0, 0], [20, 0, 0, 0, 0], [20, 0, 0, 0, 0]]; the first time's [2cab5adc, 40e723d4, 40e723d4, 40e723d4]; flagged by the set-up 0 (0x0), after it 19 (0x30); set up by lines 3 to 3; switched off: [[0, 20, 0, 0, 0], [0, 20, 0, 0, 0]]
SWITCH TEST 240 x 320: signatures, two refreshes each: as found [57e9e934, 57e9e934], on [70fbdf83, 70fbdf83], hidden [57e9e934, 57e9e934]
SWITCHED Twice, 240 x 320, 20 times, [on, hidden, as found, zero, none of them] by refresh: [[0, 20, 0, 0, 0], [0, 0, 0, 0, 20], [20, 0, 0, 0, 0], [20, 0, 0, 0, 0]]; the first time's [57e9e934, 53cab885, 70fbdf83, 70fbdf83]; flagged by the set-up 0 (0x0), after it 0 (0x0); set up by lines 0 to 0; switched off: [[0, 20, 0, 0, 0], [0, 20, 0, 0, 0]]
SWITCHED Between, 240 x 320, 20 times, [on, hidden, as found, zero, none of them] by refresh: [[0, 0, 0, 0, 20], [20, 0, 0, 0, 0], [20, 0, 0, 0, 0], [20, 0, 0, 0, 0]]; the first time's [3453b11e, 70fbdf83, 70fbdf83, 70fbdf83]; flagged by the set-up 0 (0x0), after it 0 (0x0); set up by lines 0 to 0; switched off: [[0, 20, 0, 0, 0], [0, 20, 0, 0, 0]]
SWITCHED List, 240 x 320, 20 times, [on, hidden, as found, zero, none of them] by refresh: [[0, 20, 0, 0, 0], [0, 0, 0, 10, 10], [20, 0, 0, 0, 0], [20, 0, 0, 0, 0]]; the first time's [57e9e934, 3453b11e, 70fbdf83, 70fbdf83]; flagged by the set-up 0 (0x0), after it 10 (0x20000); set up by lines 3 to 3; switched off: [[0, 20, 0, 0, 0], [0, 20, 0, 0, 0]]
SWITCHED Never, 240 x 320, 20 times, [on, hidden, as found, zero, none of them] by refresh: [[0, 20, 0, 0, 0], [0, 20, 0, 0, 0], [0, 20, 0, 0, 0], [0, 20, 0, 0, 0]]; the first time's [57e9e934, 57e9e934, 57e9e934, 57e9e934]; flagged by the set-up 0 (0x0), after it 0 (0x0); set up by lines 3 to 3; switched off: [[0, 20, 0, 0, 0], [0, 20, 0, 0, 0]]
SWITCHED Middle, 240 x 320, 20 times, [on, hidden, as found, zero, none of them] by refresh: [[0, 19, 0, 0, 1], [20, 0, 0, 0, 0], [20, 0, 0, 0, 0], [20, 0, 0, 0, 0]]; the first time's [2cab5adc, 70fbdf83, 70fbdf83, 70fbdf83]; flagged by the set-up 0 (0x0), after it 0 (0x0); set up by lines 3 to 3; switched off: [[0, 20, 0, 0, 0], [0, 20, 0, 0, 0]]
put back: the decoder reset, M24CLK 0x2
SOUND: 540 wakes, 2 late, 0 dry, 0 failed
board: speaker amplifier off
board: codec power off
RESULT: 1 of 1 films right in every picture; 0 of 4 plays as they must be
board bits put back as found: 14=0008 1C=000C
RETROPANE-FILM-OK
stack: deepest 10440 of 16384 bytes
[card log closed: the run returned; 47 sector writes before this line, 0 refused, slowest 35296 us, 0 bytes dropped]
```

## rp-blend

```
[loader: image intact after the cache flush]
[loader: card log blend-sigs-c-0001 in rplog/ on the SD and CF cards]
found: VOVRCLK 00000000 VSCTRL 0600780F VSCADR 01000000 VUBASE 00000000 GSCTRL 3C0EFA7F GSCADR 80000000
draw A: 219308 us
draw B: 217052 us
draw C: 218672 us
draw D: 218696 us
draw E: 226588 us
draw F: 132356 us
P10R 0 of 8 holes read their colours; each line: the source place in hundredths of a pixel at output pixels 24.. (across) or 152.. (down)
P10R 240x320 to 480x640 across place 20000400: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 240x320 to 480x640 across place 1E000400: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 240x320 to 480x640 across place 22000400: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 240x320 to 480x640 down place 04000400: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 240x320 to 480x640 down place 00000000: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 240x320 to 480x640 down place 08000800: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 240x320 to 480x640 down place 00000400: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 240x320 to 480x640 down place 04000000: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 240x320 to 480x640 down place 02000200: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 240x320 to 480x640 across weights Linux 04000400: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 240x320 to 480x640 across weights ours 04000400: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 240x320 to 480x640 down weights Linux 04000400: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 240x320 to 480x640 down weights ours 04000400: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 320x400 to 480x600 across place 20000555: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 320x400 to 480x600 across place 1E000555: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 320x400 to 480x600 across place 22000555: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 320x400 to 480x600 down place 04000400: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 320x400 to 480x600 down place 00000000: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 320x400 to 480x600 down place 08000800: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 320x400 to 480x600 down place 00000400: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 320x400 to 480x600 down place 04000000: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 320x400 to 480x600 down place 02000200: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 320x400 to 480x600 across weights Linux 04000400: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 320x400 to 480x600 across weights ours 04000400: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 320x400 to 480x600 down weights Linux 04000400: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 320x400 to 480x600 down weights ours 04000400: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 360x480 to 480x640 across place 20000600: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 360x480 to 480x640 across place 1E000600: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 360x480 to 480x640 across place 22000600: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 360x480 to 480x640 down place 04000400: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 360x480 to 480x640 down place 00000000: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 360x480 to 480x640 down place 08000800: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 360x480 to 480x640 down place 00000400: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 360x480 to 480x640 down place 04000000: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 360x480 to 480x640 down place 02000200: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 360x480 to 480x640 across weights Linux 04000400: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 360x480 to 480x640 across weights ours 04000400: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 360x480 to 480x640 down weights Linux 04000400: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 360x480 to 480x640 down weights ours 04000400: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 480x640 to 360x480 across place 20000AAA: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 480x640 to 360x480 across place 1E000AAA: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 480x640 to 360x480 across place 22000AAA: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 480x640 to 360x480 down place 04000400: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 480x640 to 360x480 down place 00000000: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 480x640 to 360x480 down place 08000800: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 480x640 to 360x480 down place 00000400: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 480x640 to 360x480 down place 04000000: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 480x640 to 360x480 down place 02000200: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 480x640 to 360x480 across weights Linux 04000400: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 480x640 to 360x480 across weights ours 04000400: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 480x640 to 360x480 down weights Linux 04000400: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
P10R 480x640 to 360x480 down weights ours 04000400: ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235 ?CB9CF235
restored: VOVRCLK 00000000 VSCTRL 0600780F VSCADR 01000000 VUBASE 00000000 GSCTRL 3C0EFA7F GSCADR 80000000
stack: deepest 6600 of 16384 bytes
[card log closed: the run returned; 63 sector writes before this line, 0 refused, slowest 10951 us, 0 bytes dropped]
```

## rp-storfast

```
[loader: image intact after the cache flush]
[loader: card log run-0006 in rplog/ on the SD and CF cards]
RETROPANE-STORFAST 1: storage speed-ups, device check (docs/research/storage-speed.md)
Storage test: please wait
C0 MSC2 0x7ff47f6c (the CPLD's bus, CS4 the low half)
S0 card powered up in 1560 us
[card log: the SD card was taken by the program; continuing on the CF card]
SD writes, about 30 s. Nothing to do.
F4 rp-part-a.tmp fresh: 64 KiB commands, 1545 KiB/s; the quickest 16043 us, the slowest 102124 us (command 40), 39 of 64 over twice the quickest, ok
F4 rp-part-a.tmp again: 64 KiB commands, 1638 KiB/s; the quickest 15791 us, the slowest 67831 us (command 17), 47 of 64 over twice the quickest, ok
F4 rp-part-a.tmp: room found in 2855 us, closed in 174049 us, ok
F4 rp-part-b.tmp fresh: 64 KiB commands, 2086 KiB/s; the quickest 11002 us, the slowest 107859 us (command 17), 19 of 64 over twice the quickest, ok
F4 rp-part-b.tmp again: 64 KiB commands, 1593 KiB/s; the quickest 15590 us, the slowest 89950 us (command 61), 47 of 64 over twice the quickest, ok
F4 rp-part-b.tmp: room found in 2728 us, closed in 200788 us, ok
F4 rp-part-c.tmp fresh: 256 KiB commands, 2520 KiB/s; the quickest 35286 us, the slowest 256837 us (command 2), 2 of 16 over twice the quickest, ok
F4 rp-part-c.tmp again: 256 KiB commands, 2078 KiB/s; the quickest 60884 us, the slowest 294468 us (command 15), 9 of 16 over twice the quickest, ok
F4 rp-part-c.tmp: room found in 2841 us, closed in 223622 us, ok
F4 rp-part-d.tmp fresh: 1024 KiB commands, 1204 KiB/s; the quickest 362108 us, the slowest 1218995 us (command 0), 0 of 4 over twice the quickest, ok
F4 rp-part-d.tmp again: 1024 KiB commands, 2357 KiB/s; the quickest 245121 us, the slowest 663751 us (command 3), 2 of 4 over twice the quickest, ok
F4 rp-part-d.tmp: room found in 2804 us, closed in 246401 us, ok
F4 rp-part-e.tmp fresh: 64 KiB commands, 967 KiB/s; the quickest 47130 us, the slowest 89287 us (command 0), 0 of 64 over twice the quickest, ok
F4 rp-part-e.tmp again: 64 KiB commands, 4093 KiB/s; the quickest 11260 us, the slowest 47184 us (command 21), 5 of 64 over twice the quickest, ok
F4 rp-part-e.tmp: room found in 39274 us, closed in 276888 us, ok
F4 rp-part-a.tmp: 4096 KiB read back, 0 blocks differ, ok
F4 rp-part-b.tmp: 4096 KiB read back, 0 blocks differ, ok
F4 rp-part-c.tmp: 4096 KiB read back, 0 blocks differ, ok
F4 rp-part-d.tmp: 4096 KiB read back, 0 blocks differ, ok
F4 rp-part-e.tmp: 4096 KiB read back, 0 blocks differ, ok
F4 done: 5 of 5 files; 0 left on the card
CF commands, about 20 s. Nothing to do.
C0 DMA channel 2 taken
[card log paused: the SD card was taken by the program; the CF card was taken by the program; the loader adds the rest when the program returns]
C1 attach (RESET 100 us, was 100 ms): 28 ms reset to ready; 16250976 sectors; reads by DMA from the window (0 paths refused)
T1 the slowest, 0x000fcfff (291 cycles): 3 of 3 right, ready 29 ms after the reset, 0 of 120000 register bytes wrong, 1504 ns a byte, 0 failed, one sector 511 us
T1 Windows Mobile's, 0x00020508 (54 cycles): 3 of 3 right, ready 28 ms after the reset, 0 of 120000 register bytes wrong, 362 ns a byte, 0 failed, one sector 221 us
T1 the card's own, 0x00004181 (19 cycles): 3 of 3 right, ready 27 ms after the reset, 0 of 120000 register bytes wrong, 195 ns a byte, 0 failed, one sector 180 us
T1 done
Storage test done.
RETROPANE-STORFAST: done
stack: deepest 8036 of 16384 bytes
[card log closed: the run returned; 31 sector writes before this line, 0 refused, slowest 139523 us, 0 bytes dropped]
```

## rp-tabench

```
[loader: image intact after the cache flush]
[loader: card log run-0007 in rplog/ on the SD and CF cards]
RETROPANE-TABENCH: P4, the tile accelerator against the CPU binner (docs/design/p4-ta-speed.md), MBXCLK 0x5, at the loader's clock, into a 16-bit target off screen
the TA set up once (the driver's ta::set_up, its own parameter memory 0x200000, the binner's 0x800000): ready true; DMA channel: true
WM3D textured: 33233 us a frame (20 frames drawn and shown in 664668 us) at Windows Mobile's clock; the last: fed 12 us, TA done 1963, rendered 17980, copied 4748; the picture the same
WM3D textured, straight into the screen: 19255 us a frame (20 frames drawn in 385104 us, the slowest 19260) at Windows Mobile's clock; the last: fed 13 us, TA done 1963, rendered 17276; begun at lines 49 to 623, a refresh 16568 us; the picture right
WM3D textured, straight into the screen, watched: 5 of 5 frames shown whole, 200 of 200 rows, 5 landed top down, at Windows Mobile's clock
WM3D small triangles: 33233 us a frame (20 frames drawn and shown in 664676 us) at Windows Mobile's clock; the last: fed 9805 us, TA done 10602, rendered 12984, copied 4752; the picture the same
WM3D triangles: 1425516 us a frame (3 frames drawn and shown in 4276548 us) at Windows Mobile's clock; the last: fed 342201 us, TA done 349188, rendered 1056672, copied 4748; the picture the same
WM3D triangles, each nearer than the last: 1425514 us a frame (3 frames drawn and shown in 4276544 us) at Windows Mobile's clock; the last: fed 342176 us, TA done 349162, rendered 1056672, copied 4752; the picture the same
WM3D triangles: the picture with the covered ones dropped is the same at Windows Mobile's clock
WM3D textured: 32864 us a frame (20 frames drawn and shown in 657292 us) at the OS's clock; the last: fed 12 us, TA done 1352, rendered 12492, copied 3148; the picture the same
WM3D textured, straight into the screen: 16046 us a frame (20 frames drawn in 320936 us, the slowest 16600) at the OS's clock; the last: fed 12 us, TA done 1352, rendered 11644; begun at lines 235 to 501, a refresh 16568 us; the picture right
WM3D textured, straight into the screen, watched: 5 of 5 frames shown whole, 200 of 200 rows, 5 landed top down, at the OS's clock
WM3D small triangles: 32864 us a frame (20 frames drawn and shown in 657292 us) at the OS's clock; the last: fed 6604 us, TA done 7150, rendered 8700, copied 3148; the picture the same
WM3D triangles: 975716 us a frame (3 frames drawn and shown in 2927148 us) at the OS's clock; the last: fed 252813 us, TA done 257992, rendered 705160, copied 3160; the picture the same
WM3D triangles, each nearer than the last: 975713 us a frame (3 frames drawn and shown in 2927140 us) at the OS's clock; the last: fed 252765 us, TA done 257944, rendered 705164, copied 3144; the picture the same
WM3D triangles: the picture with the covered ones dropped is the same at the OS's clock
WM3D: next, the step from Windows Mobile's 99.67 / 2 to Half-Life's clock, 125.67 / 1
WM3D textured, straight into the screen: 16220 us a frame (20 frames drawn in 324416 us, the slowest 16596) at Half-Life's clock, 125.67 / 1; the last: fed 12 us, TA done 1114, rendered 8184; begun at lines 369 to 370, a refresh 16568 us; the picture right
WM3D textured, straight into the screen, watched: 5 of 5 frames shown whole, 200 of 200 rows, 5 landed top down, at Half-Life's clock, 125.67 / 1
WM3D small triangles, straight into the screen: 16368 us a frame (20 frames drawn in 327364 us, the slowest 16576) at Half-Life's clock, 125.67 / 1; the last: fed 5051 us, TA done 5439, rendered 5224; begun at lines 485 to 485, a refresh 16568 us; the picture WRONG
WM3D triangles, straight into the screen: 646918 us a frame (3 frames drawn in 1940756 us, the slowest 647496) at Half-Life's clock, 125.67 / 1; the last: fed 222248 us, TA done 226810, rendered 419800; begun at lines 48 to 84, a refresh 16568 us; the picture right
WM3D triangles, each nearer than the last, straight into the screen: 646929 us a frame (3 frames drawn in 1940788 us, the slowest 647508) at Half-Life's clock, 125.67 / 1; the last: fed 222281 us, TA done 226841, rendered 419804; begun at lines 48 to 84, a refresh 16568 us; the picture right
WM3D: straight into the screen, small and covered triangles, 13 of 14 right
WORDS textured Dell's: 0b4526a5, 307124 pixels lit, TA 1960 us, render 17960 us at Windows Mobile's clock
WORDS textured TSP without bit 21: the same picture, 307124 pixels lit, TA 1962 us, render 17960 us; Dell's after right
WORDS textured 0x848 as 0: the same picture, 307124 pixels lit, TA 1962 us, render 17960 us; Dell's after right
WORDS textured 0x848 as 0x7FFF: the same picture, 307124 pixels lit, TA 1961 us, render 17968 us; Dell's after right
WORDS textured 0x848 as 0xFF0000: the same picture, 307124 pixels lit, TA 1961 us, render 17972 us; Dell's after right
WORDS textured 0x848 as 4: the same picture, 307124 pixels lit, TA 1961 us, render 17968 us; Dell's after right
WORDS textured 0x854 as 0: the same picture, 307124 pixels lit, TA 1961 us, render 17972 us; Dell's after right
WORDS textured 0x854 as 0.001: the same picture, 307124 pixels lit, TA 1960 us, render 17960 us; Dell's after right
WORDS textured 0x854 as 1.0: the same picture, 307124 pixels lit, TA 1961 us, render 17964 us; Dell's after right
WORDS textured 0x858 as 0: the same picture, 307124 pixels lit, TA 1961 us, render 17972 us; Dell's after right
WORDS textured 0x858 as 0.001: the same picture, 307124 pixels lit, TA 1960 us, render 17968 us; Dell's after right
WORDS textured 0x858 as 1.0: the same picture, 307124 pixels lit, TA 1960 us, render 17968 us; Dell's after right
WORDS textured 0x85C without bit 0: the same picture, 307124 pixels lit, TA 1961 us, render 17968 us; Dell's after right
WORDS textured 0x85C without bit 5: the same picture, 307124 pixels lit, TA 1962 us, render 17956 us; Dell's after right
WORDS textured 0x85C without bit 6: the same picture, 307124 pixels lit, TA 1960 us, render 17968 us; Dell's after right
WORDS textured 0x85C without bit 18: the same picture, 307124 pixels lit, TA 1961 us, render 17968 us; Dell's after right
WORDS tiny triangles Dell's: 527be965, 1284 pixels lit, TA 8108 us, render 12620 us at Windows Mobile's clock
WORDS tiny triangles TSP without bit 21: the same picture, 1284 pixels lit, TA 8110 us, render 12620 us; Dell's after right
WORDS tiny triangles 0x848 as 0: the same picture, 1284 pixels lit, TA 8108 us, render 12620 us; Dell's after right
WORDS tiny triangles 0x848 as 0x7FFF: the same picture, 1284 pixels lit, TA 8110 us, render 12620 us; Dell's after right
WORDS tiny triangles 0x848 as 0xFF0000: the same picture, 1284 pixels lit, TA 8110 us, render 12624 us; Dell's after right
WORDS tiny triangles 0x848 as 4: the same picture, 1284 pixels lit, TA 8110 us, render 12620 us; Dell's after right
WORDS tiny triangles 0x854 as 0: the same picture, 1284 pixels lit, TA 8110 us, render 12620 us; Dell's after right
WORDS tiny triangles 0x854 as 0.001: the same picture, 1284 pixels lit, TA 8110 us, render 12620 us; Dell's after right
WORDS tiny triangles 0x854 as 1.0: the same picture, 1284 pixels lit, TA 8108 us, render 12620 us; Dell's after right
WORDS tiny triangles 0x858 as 0: the same picture, 1284 pixels lit, TA 8110 us, render 12620 us; Dell's after right
WORDS tiny triangles 0x858 as 0.001: the same picture, 1284 pixels lit, TA 8109 us, render 12620 us; Dell's after right
WORDS tiny triangles 0x858 as 1.0: the same picture, 1284 pixels lit, TA 8110 us, render 12620 us; Dell's after right
WORDS tiny triangles 0x85C without bit 0: ANOTHER PICTURE, 1387 pixels lit, TA 9235 us, render 12640 us; Dell's after right
WORDS tiny triangles 0x85C without bit 5: the same picture, 1284 pixels lit, TA 8116 us, render 12620 us; Dell's after right
WORDS tiny triangles 0x85C without bit 6: ANOTHER PICTURE, 1387 pixels lit, TA 8234 us, render 12640 us; Dell's after right
WORDS tiny triangles 0x85C without bit 18: the same picture, 1284 pixels lit, TA 8110 us, render 12620 us; Dell's after right
WORDS textured Dell's: 0b4526a5, 307124 pixels lit, TA 1352 us, render 12492 us at the OS's clock
WORDS textured TSP without bit 21: the same picture, 307124 pixels lit, TA 1352 us, render 12484 us; Dell's after right
WORDS textured 0x848 as 0: the same picture, 307124 pixels lit, TA 1351 us, render 12484 us; Dell's after right
WORDS textured 0x848 as 0x7FFF: the same picture, 307124 pixels lit, TA 1352 us, render 12484 us; Dell's after right
WORDS textured 0x848 as 0xFF0000: the same picture, 307124 pixels lit, TA 1352 us, render 12488 us; Dell's after right
WORDS textured 0x848 as 4: the same picture, 307124 pixels lit, TA 1351 us, render 12488 us; Dell's after right
WORDS textured 0x854 as 0: the same picture, 307124 pixels lit, TA 1352 us, render 12488 us; Dell's after right
WORDS textured 0x854 as 0.001: the same picture, 307124 pixels lit, TA 1352 us, render 12488 us; Dell's after right
WORDS textured 0x854 as 1.0: the same picture, 307124 pixels lit, TA 1352 us, render 12488 us; Dell's after right
WORDS textured 0x858 as 0: the same picture, 307124 pixels lit, TA 1352 us, render 12492 us; Dell's after right
WORDS textured 0x858 as 0.001: the same picture, 307124 pixels lit, TA 1352 us, render 12484 us; Dell's after right
WORDS textured 0x858 as 1.0: the same picture, 307124 pixels lit, TA 1352 us, render 12492 us; Dell's after right
WORDS textured 0x85C without bit 0: the same picture, 307124 pixels lit, TA 1352 us, render 12480 us; Dell's after right
WORDS textured 0x85C without bit 5: the same picture, 307124 pixels lit, TA 1352 us, render 12484 us; Dell's after right
WORDS textured 0x85C without bit 6: the same picture, 307124 pixels lit, TA 1351 us, render 12488 us; Dell's after right
WORDS textured 0x85C without bit 18: the same picture, 307124 pixels lit, TA 1351 us, render 12488 us; Dell's after right
WORDS tiny triangles Dell's: 527be965, 1284 pixels lit, TA 5478 us, render 8416 us at the OS's clock
WORDS tiny triangles TSP without bit 21: the same picture, 1284 pixels lit, TA 5482 us, render 8416 us; Dell's after right
WORDS tiny triangles 0x848 as 0: the same picture, 1284 pixels lit, TA 5480 us, render 8412 us; Dell's after right
WORDS tiny triangles 0x848 as 0x7FFF: the same picture, 1284 pixels lit, TA 5479 us, render 8416 us; Dell's after right
WORDS tiny triangles 0x848 as 0xFF0000: the same picture, 1284 pixels lit, TA 5483 us, render 8412 us; Dell's after right
WORDS tiny triangles 0x848 as 4: the same picture, 1284 pixels lit, TA 5481 us, render 8412 us; Dell's after right
WORDS tiny triangles 0x854 as 0: the same picture, 1284 pixels lit, TA 5483 us, render 8420 us; Dell's after right
WORDS tiny triangles 0x854 as 0.001: the same picture, 1284 pixels lit, TA 5481 us, render 8416 us; Dell's after right
WORDS tiny triangles 0x854 as 1.0: the same picture, 1284 pixels lit, TA 5484 us, render 8416 us; Dell's after right
WORDS tiny triangles 0x858 as 0: the same picture, 1284 pixels lit, TA 5480 us, render 8416 us; Dell's after right
WORDS tiny triangles 0x858 as 0.001: the same picture, 1284 pixels lit, TA 5483 us, render 8416 us; Dell's after right
WORDS tiny triangles 0x858 as 1.0: the same picture, 1284 pixels lit, TA 5481 us, render 8412 us; Dell's after right
WORDS tiny triangles 0x85C without bit 0: ANOTHER PICTURE, 1387 pixels lit, TA 6218 us, render 8424 us; Dell's after right
WORDS tiny triangles 0x85C without bit 5: the same picture, 1284 pixels lit, TA 5485 us, render 8416 us; Dell's after right
WORDS tiny triangles 0x85C without bit 6: ANOTHER PICTURE, 1387 pixels lit, TA 5549 us, render 8428 us; Dell's after right
WORDS tiny triangles 0x85C without bit 18: the same picture, 1284 pixels lit, TA 5482 us, render 8416 us; Dell's after right
WORDS: 60 of 60 of Dell's words asked
RETROPANE-TABENCH: DONE - FAIL
stack: deepest 3784 of 16384 bytes
[card log closed: the run returned; 109 sector writes before this line, 0 refused, slowest 10804 us, 0 bytes dropped]
```
