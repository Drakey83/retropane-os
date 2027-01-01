# The test film by itself in the whole OS, 2026-12-31

- **Unit:** an X51v, docked, the 32 GB PNY SD card, nobody there, sound at 5%. RetroPane OS from RAM, every battery saving on, the processor at 624 MHz.
- **Image (sha256):** `1703d2f62ebb741e...`, built from 9a86e464a; its twin with a stand-in for the film chip passed the emulator.
- **Film:** the 30 s clip Dell's figure was taken with: Windows Media 9, 320 x 240, 500 kbit/s, with sound.
- **Warmth:** the battery 42.2 to 42.5 C. **Log, whole:** `local/rp-filmalone-20261231.txt`, 0 bytes dropped.

## Bad news first

- **It can't keep up:** in 20 s 472 pictures were shown and 39 left out or late, about 1 in 13. The PC's run of the same film left out 1.
- **No figure for the processor yet.** The log says 154.2 %, which can't be: the film's thread (14.4 s of the 20) was added whole to a loop that was held up by it (16.5 s "awake"). The truth lies between 72 % and 100 %; Dell's player reads 81 %. So it is **not** shown to be better, and may be worse. Nothing is booked.

## What held

- The sound had no break in any 10 s of it. The first picture came 194 ms after it was asked for.
- The film opened by itself, ended, and the X51v came back to the loader after 140 s.

## The second run, the same night: where its time goes

- **Image (sha256):** `46ae6006ee2a06d7...`, built from 867ef0a07, which counts each moment of the processor once and reads its stall counters round the film's thread. Its twin passed the emulator. **Log, whole:** `local/rp-filmsplit-20261231.txt`, 0 bytes dropped. **Warmth:** the battery 39.3 to 39.7 C.
- **It can't keep up, again:** 469 pictures shown, 42 left out or late in 20 s.
- **The processor: 93.8 %**, against 81 % for Dell's player on the same clip. **Dell's is ahead.** Not booked as our figure of the record: ours leaves pictures out, so even 93.8 % is too kind to it.
- **The film's thread by the processor's own counters** (2,182 turns, 14.2 s): work 46.6 %, waiting on data 34.6 %, write buffers full 6.7 %, waiting on instructions 11.9 %; 0.36 instructions a cycle, 36 data misses in 1,000 instructions.

**So the guess made after the first run (mostly waiting) was half right:** about half is work and half is waiting. The media
unit (R1253) was thought to help only the first half.

**Corrected the same night, with a model of the X51v's caches on the PC** (the decoder's own code, the whole film): the
decoder reads about 9,700 lines of memory a picture, so "waiting on data" is mostly the processor waiting for its own
multiplies and loads to finish, which the media unit does shorten. The misses counted are mostly writes to places that
aren't in the cache. Two copies made for every block and every row (the fade's table, the list of edges) are gone. The
waiting on instructions isn't in the decoder either (2,000 lines a picture): the likely cause, not shown, is the way
through the wall and back for each handful of rows.

## The third to fifth runs, the same night

**A mistake first.** The film program is a file of its own on the SD card (`FLMPRA.PAK`), and only the system's image was
sent. So runs three and four played with the program already on the card (343,040 bytes, sha256 `9ebd30ca66d3ec97...`),
not the media unit's, and an earlier version of this page was wrong to say the unit drew them. The log's `the media unit
in use` is the shell's word, not the program's. Run five has the right one: its log says 351,232 bytes, the build's own
size, which every run is now held against. Runs one and two loaded that same older file; whether it was their own
build's isn't shown.

| Run | Image (sha256), commit | Film program | Not asleep | By the old count | Film's thread | Shown, left out |
|---|---|---|---|---|---|---|
| 2 | `46ae6006ee2a06d7...`, 867ef0a07 | older | not counted | 93.8 % | 14.19 s | 469, 42 |
| 3 | `62f31dfba5775a7c...`, 5fa6a75d2 | older | not counted | 93.4 % | 13.53 s | 508, 0 |
| 4 | `56219eafafab7ab1...`, 658614da9 | older | **92.6 %** | 88.4 % | 13.26 s | 507, 0 |
| 5 | the same | **its own, by the media unit** | **90.8 %** | 84.5 % | 12.62 s | 506, 1 |

Each over 20 s, the sound without a break; the battery 38.0 to 38.9 C. **Logs, whole:** `local/rp-filmunit-20261231.txt`,
`rp-filmrest-20261231.txt`, `rp-filmown-20261231.txt`, 0 bytes dropped.

- **Dell's is still ahead: 81 % against 90.8 %.** Not booked. "Not asleep" is the figure to hold against Dell's (an
  idle-priority counter): it has the loop, every thread and every interrupt in it. The old count asks whether the loop
  rests only as a turn of the film begins, and reads 4 to 6 points too low.
- **It keeps up since run 3,** by the system's side alone: a program's bytes cross the wall a word at a time.
- **Between 3 and 4:** Today's pages no longer made behind the film, and `Frozen::is_empty`, which walked a table of 3,280
  entries (105 KB) before each rest only to ask whether a picture is kept, answered by a count.
- **Between 4 and 5:** the media unit. 40 % fewer instructions for the decoder on the PC gave the thread 5 % on the X51v.
  **So the count of instructions is a poor guide here:** in run 5 work is 39.5 %, waiting on data 34.1 %, on
  instructions 20.2 % (12.0 % in run 4). Where the processor waits is looked at next, on the X51v itself: 250 looks a
  second at what it runs, and its code misses counted.

## The sixth and seventh: where it waits, and the unit's real share

| Run | Image (sha256), commit | What is new | Not asleep | By the old count | Film's thread | Shown, left out |
|---|---|---|---|---|---|---|
| 6 | `d05a6904e5456253...`, b6070652f | the looks alone | 92.2 % | 87.5 % | 13.03 s | 508, 0 |
| 7 | `012d43c3bd7bc716...`, 75fb305f2 | the pictures' memory on a cache line | **85.7 %** | 79.6 % | 9.63 s | 507, 0 |

Both with their own program (351,232 bytes), 38.9 to 39.4 C, 0 bytes dropped. **Logs, whole:**
`local/rp-filmlooks-20261231.txt`, `rp-filmline-20261231.txt`.

- **Run 6 was put on the X51v though its check in the emulator had refused it** (4,824 B past the line Game Mode needs):
  the script read the run log an earlier check had left. It now deletes that log first and asks for the check's own pass.
- **The unit had drawn no block of any film.** Run 6's looks fell in the plain code (`moved`, `predict`, `upright`,
  `add_plain`) and never in the unit's block routine, which takes only rows that start on a multiple of eight. The
  program's memory started 4 past one. Every check on the PC had its memory better placed. In run 7 the unit's routines
  are there and the plain ones are gone: 6.5 points of the processor.
- More looks were taken than asked for (516 a second for 250, then 350 for 62) and their room ran out. The kernel's own
  alarm took one each time it went off, about 300 a second, found after run 9. So the looks of runs 6 to 9 cover only
  the first 6 to 10 s, and lean to moments an alarm goes off at. Their shares are a hint, not a measure.
- **Dell's is still ahead: 81 % against 85.7 %.** Not booked.

## The eighth: pictures sent by DMA, right and no faster

Image `7a7d302c16fe55a1...`, d85ed7441, its own program, 38.9 to 39.3 C, 0 bytes dropped. **Log, whole:**
`local/rp-filmdma-20261231.txt`.

- **87.8 % not asleep** (the old count 79.5 %), the film's thread 10.23 s, 508 pictures shown, none left out, the sound
  without a break. Run 7 had 85.7 %: **nothing won, and Dell's 81 % still ahead.**
- **The DMA is right:** the first 400 pieces read back from the 2700G, 202,240 words, none wrong.
- **Why nothing was won.** A film across the screen goes over as rows of 16 bytes. A band's five pieces are made in 0.1 ms
  and then none for 1 ms, and only one could wait behind the one on its way: 1.38 s of the 20 s spent waiting. Strips
  that begin in the middle of a cache line were refused and stored by the processor, and the log didn't count them.
- It also held the hinted Windows Media sound (b45479b11): 12.3 % of the looks against 13.1 %, too near to call.

## The ninth: five pieces in line, and the bus itself

Image `6ef505b0ad426fca...`, 9339e62df, its own program, 38.7 to 39.0 C, 0 bytes dropped. **Log, whole:**
`local/rp-filmqueue-20261231.txt`.

- **86.1 % not asleep** (the old count 80.2 %), the film's thread 9.94 s, 507 shown, none left out, the sound without a
  break. Run 7, with the processor storing every word itself, had 85.7 %. **Dell's 81 % still ahead.**
- **The waiting is gone:** 83 ms of the 20 s against 1.38 s, 33,801 pieces, none stored by the processor, none of
  202,240 words wrong.
- **And the time came back elsewhere.** While a picture goes over, the processor waits longer for its own memory:
  waiting on instructions went from 18.9 to 23.8 % of the film's thread. Both share one bus and the 2700G holds it. So
  a picture's way to the 2700G costs about the same whoever carries it, and no more is to be won there.

## The tenth: where all 20 seconds go

Image `6c015230d52f8782...`, 362d7a9cc, its own program, 38.7 to 39.0 C, 0 bytes dropped. **Log, whole:**
`local/rp-filmwhole-20261231.txt`. Nothing in the film's own code is new; the sampler no longer takes the kernel's alarms.

- **87.2 % not asleep**, the film's thread 9.95 s, 508 shown, none left out, the sound without a break. Runs 8 to 10 lie
  within 1.7 points of each other with no change meant to win much: about what one run can tell from another. **Dell's
  81 % still ahead.**
- **2,480 looks over the whole 20 s, none lost**, so for the first time the shares are a measure and not a hint:

| Where | Share of the looks |
|---|---|
| The film's program (the pictures) | 40.7 % |
| The system around it: the loop, the kernel, the card, the copies | 33.4 % |
| Asleep, or interrupts just opened again | 17.5 % |
| The sound decoder's program | 7.1 % |
| Another program's code | 1.3 % |

- The 17.5 % shows as one place, the last instruction of `irq_enable`: a look due while the processor sleeps is taken as
  the interrupts open again. It is more than the 12.8 % counted asleep, as any stretch with interrupts off ends there too.
- **A third of the time is the system's own**, in some forty small pieces, the kernel's copy of a picture out of the
  program's memory the largest at about 5 %.
- **What wakes the loop isn't what was first written here.** The film was taken to bring it round 250 times a second.
  The run's own count over its 60 s, 20 of them the film: the sound asked for 2,934 wakes, the film for 565, a frame for
  412. While a card's song plays the loop leaves the speaker's ring (743 ms) alone and sleeps (R659); a film's sound was
  left out of that and asked every 4 ms. So the film's own looks made rarer (e0a6ff031) can win little by themselves:
  the sound's rule has to take films in too.

## The eleventh: the film's own looks fewer, a turned strip made in place, and nothing won

Image `ec6c3f656a674415...`, e0a6ff031, its own program, 38.5 to 38.8 C, 0 bytes dropped. **Log, whole:**
`local/rp-filmloop-20261231.txt`.

- **86.5 % not asleep** against the tenth's 87.2 %: inside what two runs differ by, so nothing shown. The film's thread
  9.95 s, 508 shown, none left out, the sound without a break. **Dell's 81 % still ahead.**
- **As its log had foretold:** the film asked for 484 wakes and the sound for 3,017. The loop's rounds were the sound's.
  Next: a film's sound left to its ring as a song's is (4b076a45f), and the copy out of the program's memory asking for
  its lines ahead (3a6558caa). Both in one run: their shares tell them apart, the wakes and the kernel's copy.

## The twelfth: the sound left to its ring, the copy asking ahead

Image `1ce8f51375301255...`, 4b076a45f, its own program, 38.3 to 38.7 C, 0 bytes dropped. **Log, whole:**
`local/rp-filmride-20261231.txt`.

- **84.7 % not asleep**, the lowest so far (86.5, 87.2, 86.1 before it), 509 shown, none left out, the sound without a
  break. One run, and near what two runs differ by. **Dell's 81 % still ahead.**
- **The sound asks for no wake any more** (3,017 before). The film now asks for them all, 2,940, at the 16 ms e0a6ff031
  gave it: 71 rounds of the loop a second in place of 77.
- The kernel's copy: 3.4 % of the looks against 3.9 and 5.0 %. The right way, too near to call.
- **What a round costs:** the loop awake 10.07 s, 5.95 s of it with the film's thread at work: 4.1 s its own, some 2.9 ms
  a round if there were 72 a second. Next: one look a picture (40 ms) while a film only plays.

## The thirteenth: one look a picture, and not yet so

Image `82d744debaeb4c78...`, 942d93154, its own program, 38.4 to 38.7 C, 0 bytes dropped. **Log, whole:**
`local/rp-filmcalm-20261231.txt`.

- **82.0 % not asleep**, the lowest so far, 508 shown, none left out, the sound without a break. **Dell's 81 % still
  ahead**, now by less than two runs of ours differ by. Not booked.
- **The film still asked for 2,761 wakes** where 40 ms gives about 1,000. Every picture taken leaves room in what is read
  ahead; the next look read 16 KB into it and asked to be back in 1 ms, only to find it full. Next: such a read hurries
  the loop no more while the film only plays, and the log says what each look found.

## The fourteenth: the reads hurry nothing, and nothing won

Image `b66583480f2de5ee...`, c161ed190, its own program, 38.3 to 38.6 C, 0 bytes dropped. **Log, whole:**
`local/rp-filmreads-20261231.txt`.

- **82.3 % not asleep**, 82.0 the run before: the same, within what two runs differ by. 508 shown, none left out, the sound without a
  break. **Dell's 81 % is still ahead. Not booked.**
- **The looks do as they were meant to:** over the log's 100 s, 49 with more to read were left calm and 16 hurried for being behind. The film still
  asked for 2,836 wakes in 60 s, most of them while it was opening, closing and being looked for, not while it only played.
- **So the loop's looks are spent as a way to save.** What is left is the film's own work: its thread took 9.6 s of the 20.
  About half of that is work, a quarter waiting for its instructions to be fetched, a sixth for data. The next gain has to come from there.

## Whose instructions it waits for (from the logs above and the cache model, no new run)

- The film's thread fetches 972 lines of code in a million cycles and waits 232,000 of them, so **about 239 cycles, some
  380 ns, a line**. No look through the page tables for code: it is not the address table.
- **Four of five lines fetched are the system's, one the programs'** (the X51v's caches modelled over the whole system in
  the emulator, the same film). A round of the main loop runs some 2,600 lines not in the cache any more, about 1 ms.
- The busiest 48 KB of functions are 39 % of all fetches, 96 KB 51 %. The PXA270's own memory has 128 KB nobody uses, and
  read as data it answers in 111 ns against 491. **Worked out, not shown:** the busiest code there would take the film
  from 82 % to about 75 % (Dell's 81). First its ground: what a line of code costs from each (`group: code fetch`).
- **82.3 % is booked now as `video.cpu`**, the last run's: level with Dell's 81, not ahead. The X51v's line:
  `films: the processor not asleep 82.3 % of 20018 ms, 2058 sleeps`.

## Who ends the loop's sleeps (14:38, `8c90d81cd`)

X51v, docked, its own program, 40.0 to 40.4 C, 0 bytes dropped. Log: `local/rp-film-wakes-20261231.txt`.

`films: the loop's sleeps: 0 the film's own to their end, 74 others'; cut short by (its number, times) [(199, 1677), (149, 2), ...], 8602 ms slept in those`

- **1,677 of 1,753 sleeps in 20 s were cut short with nothing for the loop** (199: no interrupt of its own waiting). The
  sleep ended at every alarm of the one timer, the film's and the sound's threads' too, and each was a round of the
  whole loop. **85.6 % not asleep** in this run, 507 shown, none left out; not booked, the count costs something itself.
- **Mended at its source, for every page and not only a film:** where threads preempt, another thread's alarm no longer
  ends the loop's sleep (`rt::sleep_until`). Its own alarm, a finger, a button or a line it owns still do.

## What a line of code costs from each memory (14:43, `5b411b5fc`)

X51v, docked, 39.7 to 40.3 C, 0 bytes dropped. Log: `local/rp-codefetch-20261231.txt`.

`group: code fetch: 238 ns a line from the main memory, 54 from the SRAM; 8 and 8 with every line in the cache`

- **The processor's own memory hands over a line of code in under a quarter of the time**, 54 ns against 238, and 128 KB
  of it is unused. The ground for moving the busiest code there is shown.
- **Which code comes after the loop's mended sleep:** four of five lines fetched in a film were the system's, a good part
  of them the loop's needless rounds. The busiest are counted again without those, then moved.

## The loop sleeps on (15:12, `5e8ae657f`)

X51v, docked, its own program, 40.8 to 41.1 C, 0 bytes dropped. Log, whole: `local/rp-film-sleeps-20261231.txt`.

`films: the processor not asleep 67.5 % of 20014 ms, 3347 sleeps`

| The same Windows Media 9 film, 20 s of it | Windows Mobile | ours before | ours now |
|---|---|---|---|
| Processor used | 81 % | 82.3 % | **67.5 %** |

- **Ahead of Dell's, by 13.5 points**, 509 pictures shown, none left out or late, the sound without a break.
- One of the loop's 366 sleeps was cut short for nothing; before, 1,677 of 1,753. The loop was awake 7.2 s of the 20
  (11.3 before), which counts the film's work done in its rounds.
- **The 27 "pictures up too long" are the film's own.** Its file holds a picture for 100 ms in 4 places between 16.6 and
  18.1 s and in 27 between 20 and 25 s (read with ffprobe), and those are the 4 and the 27 the log counts, in both runs. Every
  picture came up when the film asks for it. The counter goes by the film's own times from now on, unless one was left out.
- **What is left:** the film's thread, 9.8 s of the 20: half of that is work, a quarter waits for code. The busiest code on the
  processor's own memory comes next (ADR-0006).

### Where the film's thread spends it: the decoder, probably slower than Dell's

- **19 ms a picture** (9,766 ms, 509 pictures; shared with whatever interrupts it, the pictures sent to the 2700G included),
  against the 11.8 and 12.1 ms Dell's decoder took by itself. Not the same test, but the gap is too wide to be only that.
  The film as a whole is ahead because the rest of ours costs less than Windows Media Player's.
- **Where** (2,481 looks, `local/rp-film-sleeps-20261231-read.txt`): 39.8 % of the 20 s in the decoder's program, no one
  place in it over 4 %: `blocks` 4.0, `smooth` 3.8, `draw` 3.5, `rp_wmmx_down_half` 2.8, `predict` 2.1.
- **What it waits for** (the X51v's own counters): 0.28 instructions a cycle; code 23.8 %, data 17.6 %, writes 10.0 %.
- **Whose code is fetched** (cache model of an older build, before the loop's sleep was mended): the system's 81 %, the
  decoder's 18 %. To be counted again.
- **Next:** `clip-mute.wmv` with nothing pacing it, for Dell's own test; then the data and write waits.

## Nothing pacing it: Dell's own test, and ours behind (18:08, `90d4f1f6c`)

X51v, docked, 42.0 to 42.3 C, 0 bytes dropped, its own program (355,840 bytes read, the size built). Image (sha256)
`95c99fa3691f48bf...`. Logs, whole: `local/rp-race-whole5-20261231.txt` and `-read.txt`. The film is `clip-mute.wmv`, the
very file Dell's decoder was given; the card's own test film was put back after.

`BENCH decode_whole_os 76 pictures/s: 725 pictures, 13008 us each, the longest turn 18828 us; 0 left out`

| The same 725 pictures | Dell's decoder | ours before | ours, the new plan |
|---|---|---|---|
| A second | 84 and 82 | some 53 | **76** |
| Each, us | 11,796 and 12,114 | some 18,800 | **13,008** |

- **Dell's is still ahead, by some 9 %.** The new plan (a strip that stays in the cache, the busiest memory on the
  processor's own, pixels asked for early, finished rows sent without copies) took a third off ours.
- **Not what was worked out.** The model said some 5 ms for the decoder alone; the emulator, whose memory costs nothing, 6.7.
  So about half of the 13 ms is the X51v's memory and what the model leaves out: the system round it, the card's reads,
  the way to the 2700G.
- **A run at 18:05 is no figure:** the new program never reached the card (a path the script got wrong), and the old one ran.
- **Next:** the same run with the processor's own counters told (work, and waiting for data, writes and code).
