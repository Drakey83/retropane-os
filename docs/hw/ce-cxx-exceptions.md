# What a Windows CE program for ARM says about its C++ errors

The data `coredll` 1550 (`__CxxFrameHandler`) is given, for the legacy layer
(ADR-0043 rule 6). Facts only, as [ce-exceptions.md](ce-exceptions.md), whose
sources and terms this page keeps. **Not reviewed yet; nothing is built from it.**

Sources: **P** the layout published for PC programs, the same in the [pelite crate](https://docs.rs/crate/pelite/latest/source/src/pe32/msvc.rs)
and [Skochinsky, *Compiler Internals*, Recon
2012](https://recon.cx/2012/schedule/attachments/45_Recon%202012%20Skochinsky%20Compiler%20Internals.pdf); **O** `tools/re/seh_count.py` on the
programs, 2026-12-25: 593 functions, **573 in THPS2 and 20 in Call of Duty 2**, none in the other images there.

| Fact | Confidence | Evidence |
|---|---|---|
| The handler's data is P's `FuncInfo`, first word `0x19930520`, the oldest of the three published: no list of thrown types, no flags | confirmed | O: 593 of 593 |
| Then: how many states, their table, how many try blocks, their table, how many address map entries, their table | confirmed | P; O: every table reads sensibly as that |
| A state's entry, 2 words: the state to go to, and the clean-up to run or 0 | confirmed | O: 1,523 of 1,523; 1,490 have a clean-up |
| An address map entry, 2 words: an address, and the state from there on (-1: none) | confirmed | O: 2,844 of 2,844; every table rises |
| 169 of those addresses lie outside the function: 149 in its clean-ups, 20 not explained | - | O |
| A try block, 5 words: its first and last state, the last state of its catches, how many catches, their table. The catches' last state may be lower than the block's own | confirmed | P; O: 16 of 16, 6 of them lower |
| A catch, 4 words (flags, type, where the object goes, its code) | likely | P; O: all 16 blocks have one catch, so the entry's length can't be told |
| Every one of the 16 catches everything (type 0, flags `0x40`) | confirmed | O |
| A clean-up is a function of its own, outside its parent, with its own `.pdata` entry, and takes the frame in `r11` | confirmed | O: 1,490 of 1,490 |

## Not known yet

- Whether a clean-up's `r11` is the parent's own or the establisher's frame:
  only 2 step it, both in functions with no `r11` frame.
- What a catch block is given and what it answers.
- The words of a thrown error (`__CxxThrowException`).

## What it is worth

The number is large and the need small. A clean-up or catch runs only once an
error is thrown, so a game that plays without one never needs this. Threads,
files, windows and drawing come first.
