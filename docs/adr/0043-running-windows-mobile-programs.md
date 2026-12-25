# ADR-0043: Running a Windows Mobile program: our own loader and system libraries, beside it in user mode

- **Status:** Proposed (a draft written 2026-12-25 for the coordinator's
  and the owner's review; rules 1 to 5 are being built as an experiment in
  the emulator, nothing of it is in a kit)
- **Date:** 2026-12-25
- **Related:** ADR-0009 (PE images; its rule 5, imports, is carried out
  here), ADR-0010 (rule 6: only our `coredll` makes system calls), ADR-0003
  (slots), ADR-0039 (Game Mode's one program), DESIGN.md §5.3 and §6,
  `docs/research/api-backlog-games.md`

## In plain words

An old program is a file that says "put me at this address, and give me
these numbered functions of `coredll`". We read the file, put it there, and
point each number at a function of ours. All of that happens inside the
program's own sandbox, so a damaged or hostile file can hurt only itself.

## Context

- The games' ranking: 8 titles need 470 system functions, 359 of them
  `coredll`'s, 33 of those in every title. Six of the eight start threads.
- Their programs have **no relocations** and must sit at `0x10000`. Their
  own DLLs have relocations. The largest program is 6.3 MiB in memory.
- They import `coredll` **by number**. Homebrew built with CeGCC imports it
  by name.
- CeGCC marks its code section writable as well (`0xE0300020`, read off a
  program of our own built with it). Our kernel's loader refuses such an
  image (ADR-0009 rule 4).
- Kernel code that parses an untrusted file is the worst place for a bug.

## What others do (findings)

| | How | What it costs |
|---|---|---|
| Windows CE 5 | The kernel loads the EXE and each DLL; an import it can't find stops the load with "not a valid application" | The file is parsed in kernel mode; the user never learns what was missing |
| Wine | Its loader and libraries live in the program's own process, over ordinary system calls | Hundreds of separate DLL files, each mapped and bound at every start |

Wine's place for the work is the right one. Its shape is not, for 64 MB.

## Decision

1. **One image, in the program's process.** `rp-ce` is a user program of
   ours holding the loader and every system library, linked as one image at
   Game Mode's large region (`0x78000000`). It starts first and loads the
   old program below it. The kernel parses only our own file, never an old
   program's.
2. **No DLL files of ours.** `coredll.dll`, `aygshell.dll`, `gx.dll` and
   the rest are tables of functions inside that image. Binding an import is
   a table look-up at load; a call is the program's own indirect branch
   straight to our function, with no stub between.
3. **The program sits where it was linked.** A new kernel call,
   `SYS_PROGRAM`, gives a process zeroed pages at `0x10000` of its own slot
   (demand-paged: untouched ones cost nothing) and then sets a range to
   code or constants. It reaches the caller's own slot only.
4. **Code is never writable, whatever the file says.** A section marked
   both is mapped as code and its write right dropped: CeGCC's programs
   then load, and one that really writes to its own code faults and ends.
5. **A missing function doesn't stop the load.** Its import points at a
   guard that ends the program only if it is called, and names the DLL and
   the function in the log and to the user. Half of what a game imports is
   never called on the way to its first screen, so this also shows, title
   by title, what to build next.
6. **What the sandbox is.** The program and `rp-ce` share one address
   space, so **nothing in `rp-ce` is protected from the program**, and
   nothing it holds is trusted. The wall is the kernel's calls. So `rp-ce`
   is granted no device: files, the registry, sound and the screen must be
   reached through calls that check. Until those calls exist an old program
   has memory, time and the log, and no way to a card.
7. **When it costs.** `rp-ce` is a file on storage, read when an old
   program starts and gone when it ends. The OS image pays only for
   `SYS_PROGRAM`.

## Hardware limit or choice?

- `0x10000`, the 32 MB slot and the numbers are choices of Windows CE that
  the programs' files hold; they can't be changed without the source.
- ARMv5 page tables have no execute-never right (silicon): "constants" can
  still be run. What can be kept is that nothing runnable *as code* is
  writable (rule 4).
- Refusing to start for one missing function was a choice. Rule 5 drops it.

## Alternatives considered

- **The kernel loads old programs (ADR-0009's plan):** pages could come from
  the card on demand and be shared between processes. It puts an untrusted
  parser in the kernel, and today's games run alone, so there is nobody to
  share with. Reopen it if plain apps run several at a time and measurements
  show the RAM matters.
- **Real DLL files of ours, bound by number:** needed only if a program
  looks inside `coredll`'s image. None is known to. `GetModuleHandle` and
  `GetProcAddress` can answer from the tables.
- **Running Microsoft's own `coredll` from the user's ROM:** it calls the
  Windows CE kernel by trap address and brings the rest of Windows Mobile
  with it. Not ours, and not allowed in the repository.

## Open questions

1. **Where the numbers come from.** DESIGN.md §5.3: from public SDK import
   libraries or `.def` files, not from Microsoft's binaries. CeGCC's import
   library, the public one on this PC, has the names and **no numbers**
   (checked 2026-12-25: 1,660 names, all by name). Until this is settled the
   loader binds by name, takes a number table as an input, and ships none:
   the games can't bind. The ways: a public `.def` with numbers; or, as
   CLEANROOM.md §5 does for the Wi-Fi firmware, reading them at install
   from the user's own device.
2. **Beside the shell.** Game Mode runs one program with everything else
   frozen: right for a game, wrong for a calculator. Running a slot process
   beside the shell is ADR-0016's and app-processes.md's work.
3. **Threads.** Game Mode allows two; the titles' number isn't known from
   their imports.
4. **The C library.** picolibc is already built for the port runner; taking
   `printf`'s family from it, not writing it again, is to be tried.

## The four lenses

| Lens | Effect |
|---|---|
| 🔁 Iterate | Load time, image bytes and RAM recorded for our own test program, then for each title; the missing-function guard ranks the next work by what runs, not by what is imported |
| ✨ Modernize | The parser out of the kernel; code never writable; a named reason in place of "not a valid application" |
| 🗄️ Legacy support | Unmodified programs at their own address, homebrew with writable code included |
| ⚡ Better / faster | One image to read, no DLLs to map or bind, no stub on a call; nothing resident when no old program runs |

## Consequences

- ADR-0009's rule 5 moves out of the kernel, and its demand paging doesn't
  apply to old programs: one is read whole at its start.
- Every system function must check what it can, and rely on the kernel for
  the rest: a bad pointer from the program faults in the program's process.
