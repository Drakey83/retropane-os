# The legacy layer: how old Windows Mobile programs run

The architecture behind [ADR-0043](../adr/0043-running-windows-mobile-programs.md).
Findings and sources: [research/legacy-layer.md](../research/legacy-layer.md).
Written 2026-12-25. **The owner picked it the same day** (all
six choices as recommended, listed in ADR-0043). **Nothing here has run on an X51v.**
Built: the interface (`personality/ce/api`), the loader
(`personality/ce/host`), 75 of `coredll`'s functions (`hal/ce`) and
the kernel's pages for a program; our own test program runs on them in the
emulator (`cargo xtask emu-game --ce`), and nothing in the shell starts an
old program yet.

## In plain words

An old program is a file that asks for numbered functions of Windows Mobile.
We put the program in a sandbox of its own and lay our versions of those
functions **right beside it**, so most of what it asks is an ordinary
function call: no message, no waiting for another part of the OS. It draws
into a picture of its own. The shell shows that picture as the program's
designers made it, unchanged, and stays in charge: if the program hangs
or crashes, its last picture stays up, it can still be closed, and
nothing else notices.

```
   the old program's own sandbox (one slot, user mode)
  +-------------------------------------------------------------+
  |  old program  --- plain calls --->  rp-ce, our libraries    |
  |  its DLLs                           windows, drawing, C     |
  |                                     library, registry copy, |
  |  its picture (ordinary memory) <--- exceptions, handles     |
  +-------------|-------------------------------|---------------+
     what changed, once a frame        few, checked requests
  ==============|============ the wall =========|================  kernel
                v                               v
        shell and compositor          files / sound / network
        frame, title, close,          each checks who asks and
        input, list of old windows    for what
                |
              2700G
```

## Three ways to build it, compared

| | A. As Windows CE did | B. Everything beside the program | C. The whole of Windows Mobile inside |
|---|---|---|---|
| Where the functions are | Thin `coredll`; windows, drawing and files in servers of ours | One library image in the program's process; services only for what is shared or must be checked | The user's own ROM, run on a pretend machine |
| A drawing call | 27.6 us as a message; 1.15 us if the servers share its thread | under 0.1 us (estimate) | A trap into the pretend kernel, then as Windows Mobile |
| Compatibility | Good; windows shared between programs come free | Good; windows between programs need a directory | Best in principle; drivers and kernel to imitate instead |
| ROM and RAM | Servers resident even with no old program running | Nothing resident | About Windows Mobile's own use, on top of ours, in 64 MB |
| Battery | More switches for the same work | Fewest | Two systems' timers |
| Security | An untrusted program talks to servers all day | The wall is a few requests | A good wall, an unmaintained system behind it |
| Modernizing | Per server | Per function, anywhere | None: it is Windows Mobile |
| **Verdict** | Loses on call cost and idle RAM | **Picked, with the changes below** | Loses on RAM and on everything we want to improve; needs Microsoft's files |

A fourth, **rewriting programs on the PC when they are installed**
(Rosetta's way), was dropped early: same processor, so there is nothing to
translate; the EXEs have no relocations, so they can't be moved; and
binding 300 imports is around a millisecond (estimate) at each start. It
would also make a PC necessary, which LegacySync must never be.

## The first pick, attacked

The first pick was B as the draft ADR had it. Its weakest points, and what
replaced them:

| Weak point | Now |
|---|---|
| Exits, exceptions, `IsBadReadPtr` and writes to code each wanted a mechanism. My own idea for exits, a page of jumps at the reserved addresses, cost 8 KB and a new kind of mapping for one call per program | **One mechanism: the kernel hands a program's fault to `rp-ce`** (below). The page of jumps is dropped |
| "Code is never writable" keeps out packed programs and code makers. It protects nothing here: ARMv5 can't mark memory "not to be run", so a hostile program simply runs its data | **Rights are what the file asks and `VirtualProtect` sets.** The wall is the kernel's calls, not page rights |
| Every old program would carry its own copy of the libraries | **Code and constants are one shared copy** in the shared area; only data is each program's |
| Programs couldn't see each other's windows. "Is another copy running?" is asked with `FindWindow` (7 of the 15 titles import it) | **The shell keeps a small directory** of old windows (class, title, handle, owner); messages between programs are copied through it |
| A program can scribble over our libraries' data | Accepted: it hurts only itself. So **nothing outside may trust what comes from that process**, and the shell owns the frame and the close button |
| Game Mode only, two threads | Game Mode first (games), then a process beside the shell (applications); threads up to the kernel's limits |
| Files read whole into memory and then copied: 13 MB for Quake III's 6.3 | **Read a page at a time** into place (`Image::load_page` already takes a reader) |

## The parts

| Part | Where | Job |
|---|---|---|
| **Interface** (`rp-ce-api`) | `personality/ce/api`; built | Every function's number; what we provide, checked while building; trap calls; handles. Read by all the others and the PC's tools |
| **Loader** | `personality/ce/host`; the code session's | Reads and checks the file in user mode, places it, binds it, guards what is missing |
| **Libraries** (`rp-ce`) | `hal/ce` for the ARM edge, safe crates behind it | The functions. The edge turns a program's pointers into checked slices; the rest forbids `unsafe` |
| **Fault desk** | kernel, small; `rp-ce` | Below |
| **Window half** | `rp-ce` | Windows, message queue, dialogs, menus: ordinary data beside the program |
| **Window directory** | shell | Old windows by handle, class and title; frame, focus, input, the close button |
| **Drawing** | `rp-ce` | GDI in software into the program's picture; one list of changed rectangles |
| **Views** | storage service | What an old program sees as its files and registry |
| **Installer** | `cab` and `setup`, built; the rest not | CABs, setup DLLs run in the sandbox |
| **Settings per title** | a data file, by the program's hash | Only for a fault proven to be the program's own |

### The interface crate, for those who build on it

- `entry(Dll::Coredll, "malloc", at)` in a `static`, through `sorted(...)`:
  a misspelled or doubled function **stops the build**. `T`, the address, is
  the caller's type, so the crate needs no `unsafe`.
- `Library::find(Key::Number(n) | Key::Name(bytes))` answers `Option`. **A
  miss has two meanings:** the program's own import gets a guard that names
  itself if ever called; `GetProcAddress` and `LoadLibrary` answer null.
- 12 bytes a function on the device. Logs give the library and number;
  `Dll::name_of` turns that into a name on the PC.
- `Trap::at(pc)`, `Trap::is_exit(pc, r0)`: which function a jump to a
  reserved address meant.
- `handles::Table`: never 0, -1, 65 or 66; closing twice is caught.

### The fault desk

A fault in an old program that paging can't settle goes to `rp-ce`'s
registered address, on that thread, with the registers saved. It is then, in
this order:

1. a jump to a reserved address: do that function (every program's exit);
2. inside one of `rp-ce`'s own careful reads (`IsBadReadPtr`): answer "bad";
3. for a handler: walk the program's `.pdata` tables to the `__except`,
   `__finally` or `catch` that wants it;
4. nobody's: end the program, log where, tell the user in plain words.

A second fault while handling the first ends the program: no loops. Until it
is built the kernel ends the program at any such fault, so an exit already
ends it; it is only reported as a crash.

### Windows, drawing and the picture

- **A thread's queue is beside the thread.** The order sent, posted, input,
  quit, paint, timer is kept exactly. `PeekMessage` with nothing waiting is a
  few instructions; Windows CE's is a call to a server, in every idle game
  loop.
- **The picture is 16-bit, in ordinary memory** (research section 6). What
  changed goes to the 2700G once a frame, with one request.
- **Programs made for 240 x 320 only draw 240 x 320** (one of the 15 titles
  outright; the rest say they can use the whole screen) and the 2700G enlarges
  it: a quarter of the pixels to draw and to send, and a smooth picture where
  Windows Mobile doubled pixels.
- **GAPI** gives the same picture's address, pitch and format; `GXEndDraw`
  hands it over. **GLES** goes to our own renderer (ADR-0026).
- `CreateDIBSection` memory is the program's own, as it expects.
- Between programs: numbers and copied text and data only, never a pointer.
  A `SendMessage` to a program that doesn't answer is given up when the shell
  marks it as not responding, instead of hanging both.

### Memory, threads, files, registry, sound

- **Memory:** the program at `0x10000`; its DLLs and `rp-ce`'s data in its
  slot; `rp-ce`'s code in the shared area; heap and thread stacks paged in on
  first touch. `WM_HIBERNATE` comes from ADR-0011's tiers.
- **Threads:** real kernel threads. A critical section nobody else holds is a
  few instructions with no kernel call.
- **Files:** a program has its own folder, a `\Windows` and registry of its
  own laid over ours read-only, and the user's documents and cards as on
  Windows Mobile. It never sees RetroPane's own files. Removing a program
  removes its layer, all of it.
- **Registry:** read at start into the process, changes written back
  together, and always at `RegFlushKey`, at close and at sleep.
- **Sound:** `waveOut` onto ADR-0032's streams.
- **Network:** `winsock` onto our own stack. `wininet`'s HTTPS uses our TLS
  1.3, so programs that go through it reach today's servers. One that brings
  its own SSL can't be helped that way.

## Security

What an old program is assumed to be: **hostile, and running with full
control of its own process.**

| It tries | What stops it |
|---|---|
| To crash or read the kernel or another program | User mode, its own slot, page rights |
| To reach a device or physical memory (`VirtualCopy`, `SetKMode`, `KernelIoControl`) | No grant. The calls answer "refused", the program goes on |
| To corrupt the OS through a bad file | The file is read in its own process |
| To confuse a service | Few requests, checked as outside input; who is asking comes from the kernel, never from the message |
| To take the screen, or hang | The shell draws the frame and owns the keys that leave; memory and thread limits |
| To spoil the system's settings or files | It writes to its own layer |

**Never locked out:** no signature is asked for, writable code runs, and an
unknown function is a refused call or a named stop, not a refused program.
**Not protected:** the user's documents and cards, which such a program may
change, as on Windows Mobile (the owner's pick, 2026-12-25). **The network**
it may use without asking (the owner, 2026-12-25: "yes they can use the
network"); that goes through our own stack, whose checks hold for it too.

## Budgets

| What | Limit | Basis |
|---|---|---|
| Resident with no old program running | 0 bytes but the kernel's part and the directory: 8 KB | rule |
| `rp-ce` code and constants, one copy | 1 MB, inside the 2 MB share in [memory-budget.md](../memory-budget.md) | target |
| `rp-ce` data for each program | 96 KB, before windows and pictures | target |
| Function table | 12 bytes each: 6.6 KB for all 551 | measured |
| Picture | 150 KB at 240 x 320, 600 KB at 480 x 640 | arithmetic |
| A call into `rp-ce` | under 60 cycles before the work | target |
| Messages for an ordinary frame | 1 | rule |
| Idle program | no wake-ups of ours | rule |

Targets are to be measured at the stage that builds them, then ratcheted.

## Testing, and how compatibility is scored

- **The corpus:** our own small programs, one per behavior, kept in the
  repository with their source; and real titles, **by name, version and hash
  only**, run from the owner's copies.
- **Each title gets the highest step it passes:** 0 refused; 1 loaded; 2 its
  first picture; 3 takes input; 4 its script played to the end (a scripted
  tap list and compared pictures); 5 on the X51v at Windows Mobile's speed or
  better. Steps 1 to 4 run in the emulator.
- **The score is a list, never one percentage:** titles at each step. A title
  that drops a step fails the build.
- **What to build next** comes from guards really reached, then from imports.
- Loader, setup and service requests are fed damaged input, as outside input
  must be.

## What is Windows CE's way only

Dropped on purpose, since no program can tell: faulting to make a call,
thread migration, server processes, three-bit handle reuse, one DLL name for
the whole system, refusing a program for one missing function, pixel
doubling, waiting for ever on a dead window, saving the whole registry.

Kept exactly, since programs depend on it: `0x10000`, the numbers, the
message order, the fixed handles 65 and 66, the exit jump, the thread page at
`0xFFFFC800`, the exception tables, the DLL search order, the 240 x 320 rule
and its `HI_RES_AWARE` exception, setup DLLs' four functions.

## Stages

In [ROADMAP](../ROADMAP.md) phase 4 (L0 to L8), smallest program first, each
with the program that proves it.

## Looks

**An old program looks as its designers made it** (the owner, 2026-12-25:
"they should look like how their designers created them to look"). Its
windows, menus, buttons and dialogs are not restyled, in Modern or in
Classic. The standard ones, which Windows Mobile drew for it, are drawn by us
as such programs expect them, with our own artwork (CLEANROOM.md).

Two things are RetroPane's own and need mock-ups when their stage comes
(R1135): the message when a program stops or needs something we lack, and how
a 240 x 320 program sits on the 480 x 640 screen with our bars.
