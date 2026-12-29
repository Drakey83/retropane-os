# ADR-0043: Running a Windows Mobile program: our libraries beside it, in its own process

- **Status:** Accepted (2026-12-25, by hand: "All six", to the sheet of six
  choices below). A prototype interface crate and a loader experiment exist;
  nothing of it is in a kit or has run on an X51v
- **Date:** 2026-12-25
- **Related:** ADR-0009 (PE images; its rule 5, imports, is carried out
  here), ADR-0010 (rule 6, and its note on trap addresses, corrected here),
  ADR-0003 (slots), ADR-0011 (memory), ADR-0016 (services), ADR-0022 and
  ADR-0034 (drawing), ADR-0032 (sound), ADR-0039 (Game Mode's one program);
  [design/legacy-layer.md](../design/legacy-layer.md) (the whole design),
  [research/legacy-layer.md](../research/legacy-layer.md) (findings, sources)

## In plain words

An old program is a file that says. We read the file inside the program's own
sandbox, put it there, and point each number at a function of ours lying
right beside it. Most calls then cost what any function call costs. Only what
other programs share, or what must be checked, goes to the rest of the OS.

## Context

- 15 real titles need 755 functions of the system, 551 of them `coredll`'s;
  434 of those 551 need nobody outside the program's process.
- Programs have no relocations and must sit at `0x10000`; they import mostly
  by number; every Microsoft-built one ends by jumping to `0xF000F7F8`.
- On the X51v a message to another process costs 27.6 us and a call through
  the kernel 1.15 us. Filling 5,200 pixels takes as long as one message.
- ARMv5 can't mark a page "not to be run".

## What others do (findings)

| | How | What it costs |
|---|---|---|
| Windows CE 5 | Thin `coredll`; each call faults into the kernel and moves the thread to a server process | Two faults a call; the kernel reads untrusted files; one missing function refuses the program |
| Wine | Libraries in the program's process, one server for what is shared | Right split; hundreds of files bound at every start |
| Darling | Began in the kernel, moved out after crashes | |
| WSL 1 | Translated the lowest interface; replaced | Never finished, slow files |

## The picks (2026-12-25)

| Choice | Picked | Not picked |
|---|---|---|
| Where our functions run | Beside the program, in its own sandbox | Separate services; the user's own Windows Mobile inside RetroPane |
| Where programs draw | Their own picture in ordinary memory, changes sent once a frame | Straight into the 2700G's memory |
| How they run | Games in Game Mode, applications as windows among ours | Everything in Game Mode |
| A function we lack | Start anyway, stop only if it is used | Refuse to start |
| Programs that change their own code | Allowed | Blocked |
| Files | Their own folder and the user's documents and cards; system files and settings changed in a private copy | Asking the first time; their own folder only |
| Network | Allowed without asking (told the same day, after the six) | |
| Looks | As the program's designers made it, not restyled (the same) | Our glass around or inside it |
| Threads in Game Mode (asked later the same day) | Up to 8 for an old program; our own games keep 2 | 2 for all |
| Files in Game Mode (the same) | A checked list: the shell finds the program's files before it freezes, the kernel reads only what is on it. Reading first. Saving (the pick, the same day: "Set-aside space"): the program writes only in a space set aside on the card before the freeze; the shell puts finished files in place after, or at the next start | The card given to the program; our file system kept running |

The rules below carry these out. Told to the user beside the sheet, not one
of the six: the numbers come from the published list (rule 2). Not put to the
user: how faults are served (rule 6), which follows from the first and fifth
picks. The message when a program stops, and a small program's place on the
screen, come with mock-ups (R1135).

## Decision

1. **One library image, `rp-ce`, in the program's process.** It holds the
   loader and every system library. The kernel reads only our own file, never
   an old program's. Code and constants are **one shared copy** for all old
   programs; data is each program's own, in its slot.
2. **No DLL files of ours.** A library is a table of functions; binding is a
   look-up at load, a call the program's own jump straight to our function.
   The tables come from **one crate, `rp-ce-api`**, with the numbers
   mingw-w64 publishes; a function we name wrongly stops the build.
3. **The program sits where it was linked.** A kernel call gives a process
   zeroed pages at `0x10000` of its own slot and nothing beyond it. The file
   is read a page at a time into place.
4. **Page rights are what the file asks for** and what the program sets
   later. This is ADR-0009 rule 4's legacy opt-in, for old programs only; our
   own keep code unwritable.
5. **A missing import doesn't stop the load:** it points at a guard that ends
   the program only if called, and gives the library and number to the log.
   **A missing function or library asked for while running answers null.**
6. **Faults go to the program first.** The kernel hands a fault that paging
   can't settle to `rp-ce`, once; it serves reserved-address calls (the exit),
   careful reads, and the program's own exception handlers. No reserved
   address is mapped.
7. **Windows, messages and drawing are done beside the program**, into a
   16-bit picture in ordinary memory. What changed goes to the compositor in
   one request a frame. The shell owns the frame, input, the close button and
   a directory of old windows; between programs only copies travel.
8. **The wall is the kernel's calls and the services' checks.** The program
   and `rp-ce` share memory, so nothing in that process is protected or
   trusted. It has no device. It reads and changes its own folder, the
   user's documents and the cards; system files and the registry are a private
   copy over ours, and RetroPane's own files are never seen.
   In Game Mode, with the shell frozen, the kernel is that wall for files: it
   holds the list the shell made and reads those blocks alone.
9. **Threads are the kernel's, waiting is ours.** The kernel starts and ends a
   program's threads, up to 8, and lets one sleep until another wakes it.
   Events, mutexes, semaphores and critical sections are words beside the
   program, so only a wait that has to wait enters the kernel. A thread's
   kernel stack is a page of the program's own memory: nothing is set aside.
10. **When it costs.** The image is read when an old program starts and gone
   when the last ends.

## Hardware limit or choice?

- `0x10000`, the numbers, the exit jump, the message order and the exception
  tables are in the programs' files: fixed.
- No "not to be run" right: silicon. So rule 4 gives up nothing the hardware
  offers.
- Faulting to make a call, server processes, refusing for one missing
  function, three-bit handle reuse, waiting for ever on a dead window: all
  were choices, and all are dropped.

## Alternatives considered, and why each lost

- **Windows CE's own shape** (thin `coredll`, a window server, a file
  server): 80 small drawing calls are 2.2 ms in messages, or 92 us through
  the kernel, against one message; and the servers stay in memory when no old
  program runs. One piece of it wins and is kept: the shell's window
  directory.
- **The user's own Windows Mobile on a pretend machine:** highest
  compatibility on paper, about twice the memory in 64 MB, nothing can be
  modernized, and it needs Microsoft's files.
- **Rewriting programs on the PC at install:** same processor, nothing to
  translate; would make a PC necessary.
- **The kernel loads old programs** (ADR-0009's plan): an untrusted file read
  in the kernel. Sharing pages between programs, its gain, is kept for our
  own libraries, where most of it is.
- **Real DLL files of ours:** needed if a program reads inside `coredll`'s
  image. None is known to. Reopen with the first.
- **This ADR's own first draft:** code never writable (locks out packed
  programs, protects nothing on ARMv5), a private copy of the libraries in
  each process, Game Mode only, names carried for binding.
- **A page of jumps at the reserved addresses:** quicker than a fault, but
  each program makes one such call in its life, and rule 6 is needed anyway.

## Open questions

1. How large `rp-ce` gets: budget 1 MB, measured from L1 on.
2. Where an old program's process runs beside the shell, and at what thread
   limit (stage L4; ADR-0016, app-processes.md).
3. The C library: `printf`'s family from picolibc, already built for the
   ports, or our own.
4. .NET Compact Framework programs: Microsoft's own runtime, installed by the
   user, should be one more old program. Not looked into (R1134).

## The four lenses

| Lens | Effect |
|---|---|
| 🔁 Iterate | Every title has a step it has reached, and may not fall back; guards reached rank the next work |
| ✨ Modernize | Untrusted files out of the kernel; hangs contained; our TLS behind `wininet`; smooth enlarging of 240 x 320 programs |
| 🗄️ Legacy support | Unmodified programs at their own address, packed ones and homebrew included |
| ⚡ Better / faster | 79% of `coredll`'s used functions without leaving the process; nothing resident when no old program runs |

## Consequences

- ADR-0009's rule 5 moves out of the kernel. ADR-0010's "trap-address calls:
  only for apps that bypass `coredll`" is wrong and is corrected there.
- The kernel gains two things only: pages at `0x10000` and the fault
  hand-over, both built, both `SYS_PROGRAM`. A fault's registers wait in the
  kernel and are asked for: nothing is written into the program's memory.
- Every request from such a process is outside input.
