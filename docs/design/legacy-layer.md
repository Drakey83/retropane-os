# The legacy layer: how old Windows Mobile programs run

The architecture behind [ADR-0043](../adr/0043-running-windows-mobile-programs.md).
Findings and sources: [research/legacy-layer.md](../research/legacy-layer.md). Written
2026-12-25. **The pick was it the same day** (all six choices as recommended, listed
in ADR-0043). **Nothing here has run on an X51v.** Built: the interface
(`personality/ce/api`), the loader (`personality/ce/host`), 75 of `coredll`'s
functions (`hal/ce`) and the kernel's pages for a program; our own test program runs
on them in the emulator (`cargo xtask emu-game --ce`), and nothing in the shell starts
an old program yet.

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
| Programs couldn't see each other's windows. "Is another copy running?" is asked with `FindWindow` (7 of the 15 titles import it) | **The shell keeps a small directory** of old windows (class, title, handle); messages between programs are copied through it |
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

### The edge between the program's code and ours

- **Ours is Thumb, a program is ARM** (2026-12-25). The whole library stays
  inside its 64 KiB in Game Mode: 62,500 bytes with 148 functions of
  `coredll`, where 144 as ARM code were 77,400. Programs for the processors
  before 2002 can't call Thumb, or return to it: their compiler moves an
  address into the program counter, which doesn't switch. So every address a
  program is given is ARM (`hal/ce/src/edge.rs`: 8 bytes each, one load more
  a call), and it is only ever called from ARM code. What Thumb costs the
  small string functions in speed is to be measured on the X51v (R1210).
- **An old program's stack is aligned to 4 bytes**, so neither `rp-ce` nor
  `hal/ce` may use the paired loads that need 8.
- **`printf` and its thirteen relatives are one function** and a number saying
  how they differ, over one engine (`format.rs`) that is exact at every
  precision, without floating point. An eight-byte argument follows the one
  before with no gap, as Windows CE passes it.
- **`VirtualAlloc`** gives regions out of the program's heap, whose pages cost
  memory only once touched. What is reserved and not yet given doesn't fault,
  as Windows CE's would. **`VirtualCopy`**, a device's registers, is always
  refused with "access denied".

### The fault desk

A fault in an old program that paging can't settle goes to `rp-ce`'s
registered address, on that thread, with the registers saved. It is then, in
this order:

1. a jump to a reserved address: do that function (every program's exit);
2. inside one of `rp-ce`'s own careful reads (`IsBadReadPtr`): answer "bad";
3. for a handler: walk the program's `.pdata` tables to the `__except`,
   `__finally` or `catch` that wants it;
4. nobody's: end the program, log where, tell the user in plain words.

A second fault while handling the first ends the program: no loops. Steps 1, 2
and 4 are built (`hal/ce/src/faults.rs`, `SYS_PROGRAM`'s fault calls); step 3
has its stack walker (`personality/ce/host/src/unwind.rs`), not wired yet; how
handlers are called is in [ce-exceptions.md](../hw/ce-exceptions.md), to be
reviewed before it is built.

The registers that say what the fault was and where are read before
interrupts are let in: read after, another thread's own fault had written
over them, and Quake 3 (three threads) ended now and then on an address of
somebody else's (2026-12-29). A program that trips while it is being closed
shows no message: it was going anyway.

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
  hands it over. **GLES** becomes the 2700G's frame words, as our ports send
  them (`personality/ce/gles`; ADR-0026).
- `CreateDIBSection` memory is the program's own, as it expects.
- Between programs: numbers and copied text and data only, never a pointer.
  A `SendMessage` to a program that doesn't answer is given up when the shell
  marks it as not responding, instead of hanging both.

#### The first window (L2), piece by piece

| Piece | Where | State |
|---|---|---|
| **Messages:** a thread's posted ones, input, quit and timers; paint and timer messages made only when nothing else waits | `personality/ce/host/src/queue.rs` | Built, PC tests; nothing calls it yet |
| **Windows:** which there are, what is over what, what must be painted (one box a window), which one a touch is for | `personality/ce/host/src/windows.rs` | Built, PC tests; nothing calls it yet |
| **Calling the program:** a window's function is called from ARM code with four words (`edge.rs`'s `call`), and never with a lock of ours held: it may call back in | `hal/ce` | `call` is built; its first test is `qsort`'s, in the emulator |
| **The functions:** `RegisterClassW`, `CreateWindowExW`, `ShowWindow`, `UpdateWindow`, `GetMessageW`, `PeekMessageW`, `DispatchMessageW`, `DefWindowProcW`, `BeginPaint` and their like, by the games' ranking | `hal/ce`, asking `rp-ce` as files do | Next |
| **Sent between threads:** the sender sleeps until the window's thread, inside `GetMessage`, has answered | `hal/ce`'s threads | To do |
| **The picture, fills, blits, text** | `rp-ce` | To do |
| **`MessageBoxW`** | `personality/ce/host/src/sys/ask.rs` | Built, PC tests only. Its look was picked 2026-12-28: the whole screen, the program's picture blurred and darkened behind. Drawn beside the program's picture in the 2700G's memory, so nothing is painted again after it |
| **The first dialog** | `rp-ce` | Next: `DialogBoxIndirectParamW`, `EndDialog` and the item texts are what most of the programs scanned lack |

- **What to check against Windows Mobile itself**, since Microsoft's pages
  for Windows CE don't say (those for desktop Windows were followed): that
  `WM_QUIT` comes whatever the filter; that a window is told it goes before
  those inside it; what `InvalidateRect` does to windows inside without
  `WS_CLIPCHILDREN`; the shortest timer (10 ms). One small test program, run
  under Windows Mobile on the X51v, settles all four (R1211).
- **Size.** The two built pieces are 5.6 KB as Thumb, and `rp-ce` had 3.0 KB left
  of its first 64 KiB. The whole stage needs an estimated 35 to 45 KB more, so the
  limit was 128 KiB from 2026-12-25. **Since 2026-12-28 it is 512 KiB (the
  decision):** 3D, sound, the message box and a program's recording are in it,
  401,404 B of the file. It is memory held only while an old program runs, and
  given back in full when it closes: the build stops at the limit
  (`size::OLD_PROGRAMS`), and the emulator's run of an old program fails if the
  second start finds less memory free than the first.

### Memory, threads, files, registry, sound

- **Memory:** the program at `0x10000`; its DLLs and `rp-ce`'s data in its
  slot; `rp-ce`'s code in the shared area; heap and thread stacks paged in on
  first touch. What a program and its libraries take is counted before it
  starts from each file's own header (the size it says it has in memory), not
  guessed from the file's length: Quake 3's libraries take 4.6 MB where the
  guess said 2.4. `WM_HIBERNATE` comes from ADR-0011's tiers.
- **Threads:** real kernel threads, up to 8 in Game Mode (the pick,
  2026-12-25; our own games keep 2). The kernel starts one, ends one, and
  lets one sleep until another wakes it; events, mutexes, semaphores and
  critical sections are words beside the program, changed under a short lock,
  so only a wait that has to wait is a kernel call. A thread more costs its 4
  KiB kernel stack, out of the program's own memory, and the pages of its own
  stack that it touches (512 KiB at most, against Windows CE's 64 KiB unless
  asked); the last page of each stack is nobody's, so one that runs over
  faults. A mutex or section lends its owner the urgency of who waits for it
  (ADR-0010 rule 7). `GetCurrentThreadId`, a read of a reserved address built
  into programs, is answered by the fault it makes (ADR-0010 rule 8's page
  isn't mapped: ADR-0043 rule 6). Not here yet: `TerminateThread`,
  `SuspendThread`, and "abandoned" for a mutex whose owner ended (the next
  waiter just gets it).
- **Files in Game Mode** (the pick, the same day): the shell is frozen, so
  before the freeze it finds the program's files and hands the kernel a
  list of names and the card's blocks each one is in. The program asks by
  name; the kernel reads what is on the list and nothing else. Reading
  first; saving goes through a space set aside (the pick, below).
  - *The list* (`rp_kernel_gamemode::files`, made by
    `shell/today/src/oldfiles.rs`): the program, its folder's whole path, then
    all in that folder, 8 levels deep, a record of 8 words each. What doesn't
    fit is counted in the log, never dropped in silence. A program in the
    card's own root gets itself alone, one among RetroPane's files isn't run.
  - *A read:* `ReadFile` and C's streams are one file underneath
    (`hal/ce/src/files.rs`). A large, even read goes from the card into the
    program's memory, 32 KiB a call, through one buffer of the kernel's; a
    small or crooked one through 4 KiB of the program's own heap. What a
    file's last block holds past its end is some other file's old data, and
    is never handed over.
  - *While the kernel reads, nothing else of the program runs* (at most
    32 KiB). Its sound will need to be ahead by that much; to be measured on
    the X51v.
  - *Not here yet:* file times (0), names matched past A to Z without regard to case, files
    that lie outside its folder.
  - *Where its installer would have put it* (2026-12-29): a program with a
    fixed place written in it (`\Heretic\heretic.wad`) finds that file in its
    own folder, and what it makes there goes there. The longest end of the
    path that its folder has is taken; `\Windows` stays what it is (rule 8
    holds: nothing outside its folder is read or written).
  - *Files opened as memory* (2026-12-29): a long one comes in 64 KiB pieces
    as it is touched and goes back to its file when memory is short
    (`hal/ce/src/views.rs`), so a program may open more than there is room
    for. A piece still all zeros is never written to the card. The file stays
    open until its last view ends, though the program closed it.
  - *A program on the CF card* (2026-12-29): that card is only read. What the
    program writes goes to the set-aside space on the SD card, where it reads
    it back; when it ends that is let go (R1445). Its recording goes to the
    SD card too.
  - *Pictures* (2026-12-29): `imgdecmp.dll` and the shell's picture loaders
    read GIF, JPEG, PNG and BMP by one small reader of ours (`lib/still`).
  - *Saving: A, the pick* (2026-12-25, "Set-aside space"; built the same day,
    host tests only so far: not run in the emulator or on an X51v). What is
    at stake: a save lost or half-written when the battery goes or the game
    crashes.

    | Way | A crash or a dead battery while saving | Cost |
    |---|---|---|
    | **A. A space set aside (picked)** | The old save stays whole; the new one is put in place after the game, or at the next start if the device went off | Some MiB of the card, kept from game to game; a copy of what was saved when the game ends |
    | B. Over the old file at once | Can leave a save that is half old, half new | None, but a file can't grow: the kernel has no file system |
    | C. Kept in memory until the game ends | All saves since the start are lost | Memory the game needs |

    In A the kernel may write in the set-aside space and nowhere else, so a
    hostile program can spoil only its own folder's files. The shell puts
    each file in place by copy-then-swap (ADR-0013 rule 2), and only one the
    program finished writing. The program reads its new save back at once.
  - *How A is built.* The space is `RPSYS/OLDSAVE.SPC`, 8 MiB, one run of
    blocks, made of zeros once a card. Its first 4 KiB are the shell's own
    (whose saves wait); the kernel lets the program read and write the rest.
    There, two tables take turns: each says which 4 KiB pages make up each
    file. A changed page always goes to a page no table names, and closing or
    flushing a file writes the other table, so the last whole table is always
    true (`rp_kernel_gamemode::space`, `personality/ce/host/src/saves.rs`).
    The shell reads the tables as hostile (`shell/today/src/oldsaves.rs`);
    each of its steps can be done twice and come out the same, so a battery
    gone at any write is put right by doing it all again.
  - *What the program sees.* A file closed or flushed counts; one still open
    when it ends normally is closed for it, one open when it crashes stays as
    it was. A second opener of a file being written is refused (Windows'
    sharing violation), whatever sharing it asked for. With no space (a card
    with no 8 MiB in one piece, or saves that couldn't be put in place yet) it
    is told "access denied", and the log says why.
  - *Which program:* named by `RPSYS/OLDPROG.TXT` until there is a screen to
    choose one on (the to pick; R1212). Read only when the game started is
    `rp-ce` itself, which says so in its file's header (`cargo xtask` writes
    it there): Half-Life started with that file on the card walks no folder
    and makes no space (`cargo xtask emu-game --ce-other`).
  - *Whether saves wait* is asked at the start and after a game on the card
    already opened for its cut-short writes: a look-up, and one block more
    where the space exists. Nothing is opened or written for it.
- **Out of the OS until it can be started** (2026-12-26). The shell's and
  the kernel's part measured 33,088 B loaded and nothing zeroed against kit
  21 (514c3ab10 against cc086d1cf). Nobody can start an old program from the
  screen yet, so only the checks' own build has it (`RP_TODAY_OLD_PROGRAMS`,
  `rp_kernel_os::OLD_PROGRAMS`). Full `cargo xtask ci` builds both, and
  `emu-game`'s probe finds every one of its calls refused in the OS's own.
  The screen to choose a program on (R1212) turns it on.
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
change, as on Windows Mobile (the pick, 2026-12-25). **The network** it may
use without asking (2026-12-25); that goes through our own stack, whose
checks hold for it too.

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
  only**, run from the copies.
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

## The one door, and what goes round it

Built 2026-12-28 (`hal/ce/src/ways.rs`, `personality/ce/host/src/sys/`).

- **One door.** Every library function in safe code is reached by an eight-byte
  jump that says its number; its arguments are laid out one after another as
  Windows CE passes them. All that is behind it is safe Rust, given a `Machine`
  (the program's memory, the device), so the PC tests it with a pretended
  program.
- **Arithmetic goes round it.** An old compiler calls the system for every
  `a * b`. The program's import points straight at our hand-written ARM
  routines, with nothing in between.
- **Windows are the program's own memory.** Making one, asking for a message
  or painting crosses into no other process and not into the kernel.
- **Drawn off screen, shown once.** What changed is put on the glass as the
  program comes to rest.
- **A game that never says a frame is done is seen all the same.** On Windows
  Mobile the memory `GXBeginDraw` gives is the glass itself, so a game may ask
  for it once and never call `GXEndDraw` (Pocket Duke3D). Here that memory is
  shown when such a game asks for its messages, 40 times a second at most, and
  the first `GXEndDraw` turns this off: a game that says when it is done is
  shown then, and never half drawn.
- **There is spare room before and after the screen's memory.** On Windows
  Mobile the display's memory goes on past the last row, so a game that draws
  one too many harms nothing. Pocket Duke3D does at every frame (960 bytes,
  measured in the emulator), and here they fell on its sound's buffers.
- **A tap is read to its end in one look.** The pen's filter needs a few
  readings before it is sure of a landing or a lift, and it got one each time
  the program asked: a game that asks once a frame, 20 times a second, saw 21
  of 70 recorded taps, and a lift up to 376 ms late. The look now stays until
  the landing or the lift is settled: 70 of 70, 52 ms at most (the recorded
  taps replayed on the PC, `drivers/touch-cal/tests/replay.rs`; not yet run
  on the X51v).
- **A program may share as many blocks of memory with itself as it asks
  for** (`CreateFileMapping` with no file). SDL on Windows CE takes one for
  every picture past 64 KiB, so a game holds dozens; there were 16 places,
  and Warcraft II's first mission ended at the 17th. A place is taken from
  the heap when it is first needed, up to the 4,096 a handle can name.
- **Open files, events, locks, timers and waiting messages have no small
  ends either.** There were 32, 64, 16 and 64 places; now 1,024 files,
  1,024 events, locks and threads together, 256 timers and 1,024 messages a
  thread, each taken from the heap when first needed: guards against a
  program that never gives one back, not sizes to fit in. `hello.c` holds
  200 files, 200 events and 200 blocks of memory at once.
- **A path's `.` and `..` are worked out before the file is looked for.** The
  card's list has whole names, so `data/../campaigns/x.png` was found nowhere
  and Warcraft II ended. A way up stops at the first folder, and a new file
  asked for above the program's folder is still made inside it.
- **Picture memory is moved together when a new picture finds no place.** The
  pictures keep their order, and each is moved once, down; a game that fills
  the 2700G's memory with its levels (Quake 3) then goes on.
- **The aim is Windows Mobile's speed or better, part by part;** it is claimed
  only from the X51v (R1348).

## Stages

In [ROADMAP](../ROADMAP.md) phase 4 (L0 to L8), smallest program first, each
with the program that proves it.

## Looks

**An old program looks as its designers made it** (2026-12-25). Its windows,
menus, buttons and dialogs are not restyled, in Modern or in Classic. The
standard ones, which Windows Mobile drew for it, are drawn by us as such
programs expect them, with our own artwork (CLEANROOM.md).

Two things are RetroPane's own and need mock-ups when their stage comes
(R1135): the message when a program stops or needs something we lack, and how
a 240 x 320 program sits on the 480 x 640 screen with our bars.
