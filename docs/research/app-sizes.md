# What the two largest app programs carry (R527)

Measured 2026-12-06 on this branch's release builds (`llvm-nm --size-sort`
over the linked program, grouped by the crate each symbol belongs to).
Both are built for size already. A program's slot is 256 KiB
(`rp_today::program::SLOT`) and holds its code, its data **and** its
zeroed RAM.

| | Calendar | Contacts |
|---|---|---|
| Code | 182,288 B | 184,038 B |
| Data | 8,239 B | 4,224 B |
| Zeroed RAM | 17,724 B | 51,080 B |
| **In the slot** | **~208 KB of 256** | **~239 KB of 256** |
| File on the card (`.pe`) | 201,216 B | 199,680 B |

**Contacts is about 23 KB from its slot's end** (its zeroed RAM is three
times Calendar's: the 48 people it lists and its card scratch). It is the
one to watch; the build refuses a file past the slot, and the loader
refuses a view past it, so it fails at build time, not on the device.

By crate:

| Crate | Calendar | Contacts |
|---|---|---|
| The app's own code | 114,004 | 92,268 |
| `rp_pim` (store, files, zones, JPEG) | 45,911 | 59,774 |
| `rp_app` (the shared kit) | 15,228 | 11,644 |
| `core` (the language's library) | 8,332 | 13,888 |
| `rp_draw` | 792 | 3,360 |
| Everything else | ~6,300 | ~7,300 |

The largest single pieces:

| Calendar | Bytes | Contacts | Bytes |
|---|---|---|---|
| `draw` (every view's drawing) | 26,156 | `draw` | 31,208 |
| `event` | 12,752 | the vCard reader | 10,864 |
| the file's time-zone reader (`ics::file_zones`) | 9,536 | `event` | 9,488 |
| the zone names table | 6,939 | `net_answer` | 6,524 |
| `home`, `edit_view`, `net_answer` | ~6,700 each | the library's sort, for one call | 5,060 |
| the event reader | 4,360 | the JPEG decoder (scan, headers) | 8,580 |

## Levers, in the order they pay (rule 0: measured first, none taken on faith)

1. **Done 2026-12-06: Contacts' one `sort_unstable_by_key` call** pulled
   in 5,060 bytes of the library's quicksort to order 48 names. An
   insertion sort does it in a pass (the list is in order from one
   painting to the next). The same lever took 6.7 KB off `rp-today`
   (R208).
2. **The file readers are in every opening of the app** though used only
   on an import: Calendar's zone reader and event reader (~14 KB),
   Contacts' vCard reader and writer and JPEG decoder (~23 KB). With
   programs kept compressed (R507) they cost storage only; split into a
   second program loaded for an import they would leave the slot. To
   measure: how often an import runs against 14-23 KB of slot.
3. **Contacts' zeroed RAM (51 KB)**: which arrays, and whether the card
   scratch can be the shell's (lent for the call) instead of the
   program's own.
4. **`draw` at 26-31 KB** is every view in one function (inlined): split
   by view it is no smaller, but the linker map would show what repeats
   across views (row drawing, headers) and could be one routine.

What would overturn the order: R507's measurement (if a compressed
program opens as fast, lever 2 is storage only and falls to last).
