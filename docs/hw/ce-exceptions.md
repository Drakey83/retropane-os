# How a Windows CE program for ARM asks for its errors back

What an old program's files say and expect when it uses `__try`, for the
legacy layer (ADR-0043 rule 6). Facts only (docs/CLEANROOM.md 4); no code of
anyone's is here. Nothing more is built from the parts marked "O" until this
page is merged and reviewed on its own ("Built before the review", below).

Sources:

- **D** Microsoft's public documentation for Windows CE 5.0:
  [function entries](https://learn.microsoft.com/en-us/previous-versions/windows/embedded/ms940664(v=msdn.10)),
  [PDATA_EH](https://learn.microsoft.com/en-us/previous-versions/windows/embedded/ms940765(v=msdn.10)),
  [virtual unwinding](https://learn.microsoft.com/en-us/previous-versions/windows/embedded/ms937382(v=msdn.10)).
- **H** the open headers CeGCC 9.3.0 installs
  (`arm-mingw32ce/include/excpt.h`, `winnt.h`).
- **N** mingw-w64's published list of `coredll`'s names and numbers
  (`mingw-w64-crt/libce/coredll.def`; ours: `personality/ce/api/src/numbers`).
- **O** observed 2026-12-25 by [`tools/re/seh_count.py`](../../tools/re/seh_count.py),
  which prints counts and nothing else, over files on the owner's PC, read
  there and never copied here. Two kinds, counted apart, each file once:
  - **apps**: 15 images of the owner's own old programs (`local/apps`);
  - **system**: 1,739 images of Windows Mobile and Dell, from the devices'
    own ROMs and Dell's and Broadcom's Bluetooth packages (`local/re`,
    `local/imgfs-a08`, `imgfs-l11`, `imgfs-l16`), `gwes.exe` and `nk.exe`
    among them. Only their tables, and which registers a function uses
    first or its frame's making, were counted.

"Likely" becomes "confirmed" for the calling facts when a program has run
with them.

## Finding the handler

| Fact | Confidence | Evidence |
|---|---|---|
| `.pdata`: 8 bytes a function: its address, then prolog length (8 bits) and length (22), in instructions; bit 30 set: ARM, clear: Thumb; bit 31: it has a handler | confirmed | D |
| The table is sorted by address | confirmed | O: 1,351 of 1,355 images with one (apps 15 of 15); the 4 others are damaged extracts, most of their addresses outside the image |
| The handler's address and its data's are the two words before the function | confirmed | D (they precede it), O (the order: every one read so gave a range inside its function) |
| A frame too large for a constant is made by adding a loaded negative number to `sp`, or subtracting a loaded one | confirmed | O: 5,237 (apps 236) and 190 functions; 4 more whose load isn't in the prolog, all system files |
| `coredll` 87 is `__C_specific_handler`, 1550 `__CxxFrameHandler` | confirmed | N |
| A function's handler is one of those two through an import thunk, or the program's own code | confirmed | O: apps 21, 593 and 5; system 149, 0 and 25,375 |
| A handler takes the exception record, the establisher's frame, the context and the dispatcher's context | likely | H gives the dispatcher context's four fields; the order is the family's (Windows NT's), not stated for CE |
| It answers continue execution 0, continue search 1, nested exception 2, collided unwind 3 | likely | H. CeGCC's header has a fifth, "execute handler" 4, that Wine's and mingw-w64's don't: no CE evidence for it, so not to be relied on |

## The C handler's data

| Fact | Confidence | Evidence |
|---|---|---|
| A count, then 16 bytes a guarded range: its start, its end, a function, a jump address | confirmed | O: 180 of 180 ranges lie inside their function (apps 24) |
| Jump address 0: a `__finally`; the function is its block | likely | O: 9 (apps 6) |
| Otherwise an `__except`: the function is its filter, the jump address its block, inside the parent function past the prolog | confirmed | O: 171 of 171 |
| Of two ranges one inside the other, the inner is listed first | likely | O: 4 of 4 |

## Calling them

| Fact | Confidence | Evidence |
|---|---|---|
| A filter answers in `r0`: 1 run the block, 0 look further, -1 go on where it happened | confirmed | D (the language's values), O: 98 of 171 filters only answer 1 |
| A filter takes the exception's pointers in `r0` | likely | O: 59 read `r0` first. The other 14: 2 read only `r11`, 8 read nothing passed to them, 4 call or branch before they read anything, so what they take can't be told this way |
| It takes no other argument but `r11` | likely | O: none of the 167 that can be told reads `r1`-`r3` |
| A filter or `__finally` that uses its parent's variables takes the establisher's frame in `r11`, and makes the parent's own `r11` from it | likely | O: 14 of 14 (apps 9), read, not run |
| The establisher's frame is the parent's `sp` as it was on entry, before its prolog | likely | O: in all 14 the step it takes equals the parent's own. Microsoft's unwinding page doesn't define the frame |
| An `__except` block starts with the parent's `r11` and `sp` as its body had them | likely | O: 99 of 171 read `r11` first, with no step of their own seen |
| It has the exception's code in `r0` | likely | O: 55 read `r0` first; in the first count nearly all of them had a filter that reads the record |

## Built before the review

`personality/ce/host/src/unwind.rs` (3b065d9f, unmerged, wired to nothing)
already uses two rows: the two words before the function in the order given,
and the large frame made by adding a negative number, which was put in after
the count showed it. The rest of it is from D and the ARM architecture. The
instruction sequences in its tests were written for them by its author, not
taken from any file.

## Not known yet

- What a `__finally` block is passed: 2 of 9 read `r0`. Whether it was
  reached by an error is a fair guess, not a fact.
- The order filters and `__finally` blocks run in when ranges nest, or when
  a jump leaves several functions. The language's own rule (every filter
  outward first, then the `__finally` blocks passed over, innermost first) is
  documented; how the C handler is told which pass it is in is not known here.
- How a jump out of a `__try` by the program itself reaches its `__finally`.
- The C++ handler's data (`__CxxFrameHandler`): not looked at. In the
  owner's programs it is by far the commoner of the two (593 against 21).
- What a program's own handler expects.
- A fault inside an epilog, or inside a handler.
