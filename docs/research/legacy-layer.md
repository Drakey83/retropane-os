# Running old Windows Mobile programs: what we found

Research for [ADR-0043](../adr/0043-running-windows-mobile-programs.md) and
[design/legacy-layer.md](../design/legacy-layer.md), 2026-12-25. Interface
facts and public sources only ([CLEANROOM.md](../CLEANROOM.md)): no
Microsoft source, no disassembly. "Measured" names where; "estimate" is said.

## 1. Where the project stood

| | State on 2026-12-25 |
|---|---|
| Built | PE reading, checking and relocating (`kernel/pe`); CAB and setup-script readers (`personality/ce/cab`, `setup`); the import scanner (`tools/apiscan`); the thread and TLS page programs read directly (KData); user mode, slots, demand paging, messages between processes (ADR-0016) |
| Being built (the code session) | A loader in the program's own process, missing-function guards, the first C functions of `coredll`, a CeGCC test program |
| Designed only | Windows, GDI, GAPI and GLES for old programs; files and registry as they see them; installing a CAB on the device |
| Assumed, and wrong | That only programs which bypass `coredll` make trap-address calls (ADR-0010): **every Microsoft-built program makes one, to exit** (section 2). That no public number list exists (draft ADR-0043): one does (section 4). That "code is never writable" costs nothing: it locks out self-unpacking programs |
| Missing | Fault delivery to a program's own handlers; semaphores; more than two threads in Game Mode; anything that lets an old program run beside the shell |

## 2. What real programs do

15 titles from the owner's own copies, read only and kept local: AximDiag,
Call of Duty 2, CityTime, Doom, Doom II, Enigmo, Geo Rally, HaRET, Heretic,
Quake III, Stuntcar Extreme, Tony Hawk's Pro Skater 2, Toy Golf, Virtual
Pool (GLES and software). They are mostly games: section 7 says what that
hides.

- **1,155 distinct functions, 551 of them `coredll`'s.** A program needs 124
  (HaRET) to 376 (AximDiag) functions of the system, not counting DLLs it
  brings itself.
- **By number:** `coredll` 5,166 imports by number against 257 by name;
  `aygshell`, MFC and most of GLES by number too. **By name:** `gx`,
  `winsock`, `ws2`, `ole32`, `oleaut32`, `iphlpapi`, `mmtimer`.
- **Every EXE sits at `0x10000` with no relocations**; every DLL has them.
  Subsystem versions 2.10 to 4.20. No .NET program among them.
- **Every module built with Microsoft's tools jumps to `0xF000F7F8` with
  `r0` = 66 once** (39 modules): "end the current process", made by the C
  start-up code linked into the program. Reserved addresses count down from
  `0xF0010000`, four bytes a function, 256 a set; this is set 2, function 2.
- **Looked up while running, which import tables don't show:** GAPI
  functions in 7 titles, GLES in 3, `SHFullScreen` in 3. Stuntcar and Toy
  Golf try `libGLES_CM.dll`, `GamesSDK.dll` and `ImmVibe.dll` to see what the
  device has: **a miss must answer null**, or they never reach the path that
  works. Quake III asks for `VirtualCopy`, `AllocPhysMem`, `CacheSync`,
  `DDRAW.DLL` the same way.
- **Read straight from memory:** the thread's number at `0xFFFFC808`, by
  seven modules, FMOD and ATL among them.
- **The awkward functions:** structured exceptions in 13 titles, C++ ones in
  2, threads in 11, `VirtualProtect` in 2, `SetKMode` in 2, `KernelIoControl`
  in 4, `CreateProcess` in 2, `FlushInstructionCache` in 2, `TerminateThread`
  in 2, memory-mapped files in 2, CE databases and COM in the two
  applications. `FindWindow` in 7, `SetForegroundWindow` in 11: programs do
  look past their own windows.
- **Code both writable and runnable:** HaRET and CeGCC programs, no
  commercial title here. Packed ones exist: UPX packs Windows CE ARM files
  since 2006 ([its news file](https://sources.debian.org/src/upx-ucl/3.05-1/NEWS/)),
  and Virus Bulletin described ones that decrypt themselves and then call
  `FlushInstructionCache` (P. Brulez, 2005).

### Where the 551 functions would do their work

Sorted by name and by hand (which side does the work, not what was built):

| Kind | Functions | Can be done wholly beside the program? |
|---|---|---|
| C library, soft float, text, time arithmetic | 226 | yes |
| Windows, messages, dialogs, input | 120 | yes, but for other programs' windows |
| Drawing (GDI) | 45 | yes; the finished picture is handed over |
| Files, registry, databases | 39 | no: a service must check |
| Threads and waiting | 34 | the uncontended half |
| Sound | 28 | the ring's filling; not its opening |
| Memory | 27 | but for getting pages |
| Loading, exceptions | 16 | but for the fault's first step |
| The machine (power, kernel mode, notifications) | 16 | no |

**434 of 551 (79%) need nobody else.**

### The order that reaches the most titles soonest

Cheapest next title each time; the count is new system functions:

| Title | New | Total | What it adds |
|---|---|---|---|
| HaRET | 124 | 124 | the C library, a dialog, sockets (its own job needs kernel mode and is out of reach) |
| Stuntcar Extreme | 93 | 217 | C++ library, threads, sound |
| Toy Golf | 33 | 250 | files, drawing |
| Virtual Pool (software) | 51 | 301 | GAPI |
| Virtual Pool (GLES) | 50 | 351 | GLES |
| Geo Rally, COD2 | 38 | 389 | |
| Heretic, Doom, Doom II | 38 | 427 | |
| Enigmo, THPS2, Quake III | 116 | 543 | recording, timers, C++ exceptions |
| AximDiag, CityTime | 212 | 755 | dialogs, COM, databases |

So **about 300 functions run three 2D titles, and 427 run nine**; the two
applications need as much again as the last seven games together.

## 3. How Windows CE does it, and what programs rely on

| Behavior | Source | Programs depend on it? |
|---|---|---|
| A call jumps to an invalid address; the kernel maps the arguments and moves the thread into the server's process; another fault on the way back | [Sue Loh, Inside Windows CE API Calls](https://learn.microsoft.com/en-us/archive/blogs/ce_base/inside-windows-ce-api-calls) | **No**, but for the exit call above |
| 32 MB slots, 32 processes; CE 6 moved windows and files into the kernel for speed | [CE 6 kernel overview](https://learn.microsoft.com/en-us/previous-versions/aa908989(v=msdn.10)) | The address `0x10000`: yes. 32 processes, the servers' place: no |
| A pointer or handle of one process works in another (CE 5) | same | A few system tools; only HaRET among these titles opens another process |
| Handles reused after three bits of count, so one may be destroyed while in use | "Handle Tables: Windows CE 5.0 vs. 6.0", Microsoft (search summary; the page itself is gone) | No: only on opaque 32-bit values and the fixed 65 and 66 |
| `GetMessage` serves sent, posted, input, quit, paint, timer, in that order | [Receiving and Dispatching Messages](https://learn.microsoft.com/en-us/previous-versions/aa929824(v=msdn.10)) | **Yes**: games paint in idle loops built on it |
| `SendMessage` waits for ever | same family | The waiting: yes. For ever, on a dead program: no |
| A DLL is known by its bare name: a second file of that name anywhere gives the first | [LoadLibrary](https://learn.microsoft.com/en-us/previous-versions/windows/embedded/ms886736(v=msdn.10)) | **Yes** inside one program; across programs it was a source of clashes |
| Search order: the path given, the program's folder, `\Windows`, the ROM, a system path | same | Yes |
| One missing function refuses the program | observed | No |
| Exceptions are found through tables in the file (`.pdata`) and by reading a function's first instructions backward | [PDATA](https://learn.microsoft.com/en-us/previous-versions/windows/embedded/ms940664(v=msdn.10)), [Virtual Unwinding](https://learn.microsoft.com/en-us/previous-versions/windows/embedded/ms937382(v=msdn.10)) | **Yes**: the tables are in the programs |
| A program with subsystem 4.20 or lower and no `HI_RES_AWARE` resource sees a 240 x 320 screen, scaled up | [High Resolution Legacy Support](https://learn.microsoft.com/en-us/previous-versions/bb416287(v=msdn.10)) | **Yes**, though rarely here: all 15 titles are 4.20 or lower, and 14 carry the resource and draw for the real screen (AximDiag and a second Toy Golf program don't). The crude scaling: no |
| GAPI hands over the screen's own memory | [GAPI](https://learn.microsoft.com/en-us/previous-versions/ms831628(v=msdn.10)) | A pointer, a pitch and a format: yes. That it is the real screen: no |
| The registry saved when asked, or at every close | [RegFlushKey](https://msdn.microsoft.com/en-us/library/ms891455.aspx) | That a value written is there next time: yes. When it is written: no |
| Setup: `Install_Init`, files, registry, `Install_Exit` from the CAB's own DLL | [Setup.dll](https://learn.microsoft.com/en-us/previous-versions/aa924308(v=msdn.10)) | **Yes**, for CABs with one |

## 4. The function numbers

Settled. mingw-w64 publishes them in its Windows CE import lists
([`mingw-w64-crt/libce`, v3.x](https://third-party-mirror.googlesource.com/mingw-w64/+/refs/heads/v3.x/mingw-w64-crt/libce)):
`coredll` 1,867, `aygshell` 425, `commctrl` 67, `ceshell` 77. CLEANROOM
section 3 allows published import libraries.

Each name was checked, by hash, against the export table of the owner's own
device: of the 1,858 `coredll` numbers both name, **1,847 agree letter for
letter** and 11 are the same function under its C++ name. None names another
function. All 551 that the titles need are among the 1,847. The committed
lists hold the public file's names; those that agree were written out from
the local copy of the same facts instead of being downloaded.

Known gaps: Windows Mobile 6.1's own additions (fibers 1480-1485 and
2515-2523) and `LocalAllocTrace` (55) aren't in the public file; no title
needs one. `libGLES_CL`'s numbers are Intel's
([gles-games.md](gles-games.md)).

## 5. How others run foreign programs

| System | How | What it teaches here |
|---|---|---|
| Wine | Its libraries sit in the program's process; one server holds what processes share ([architecture](https://gitlab.winehq.org/wine/wine/-/wikis/Wine-Developer's-Guide/Architecture-Overview)) | The right split. The server became the slow part for games, and waiting on events was later moved out of it (general knowledge, not from that page). Building its DLLs as Unix libraries is a choice it has been undoing since: a program looks inside a DLL |
| Proton | Wine plus settings per game, sent by Steam ([README](https://github.com/ValveSoftware/Proton)) | Per-title settings are normal. Wine's own rule: only once it is shown not to be Wine's bug |
| WoW64 | A thin layer turns each 32-bit system call into a 64-bit one; file and registry paths are redirected ([Microsoft](https://learn.microsoft.com/en-us/windows/win32/winprog64/wow64-implementation-details)) | Redirecting paths lets old and new live apart without the old one knowing |
| WSL 1, then 2 | Linux calls translated onto Windows; replaced by a real Linux kernel ([Microsoft](https://learn.microsoft.com/en-us/windows/wsl/compare-versions)) | Translating the lowest, widest interface never got finished, and file calls stayed slow |
| Darling | macOS on Linux; a kernel module at first, replaced by a user-mode server after crashes and freezes ([docs](https://docs.darlinghq.org/internals/darlingserver/index.html)) | Keep it out of the kernel, even where the kernel is faster |
| Rosetta 2 | Translates ahead of time and keeps the result; programs that make code while running still work; after macOS 27 a part stays for old games ([Apple](https://developer.apple.com/documentation/apple-silicon/about-the-rosetta-translation-environment)) | Allow programs that write code. Old games outlive every plan to stop |
| Box86, FEX | Run the program's own code translated, but swap well-known libraries for native ones ([Box86](https://github.com/ptitSeb/box86), [FEX 2208](https://fex-emu.com/FEX-2208/)) | Swapping at the library's edge wins most of the speed; pointers and callbacks crossing it are where the bugs are. Our edge has neither: same processor, same memory |
| CERF | Began by replacing only `coredll` on a PC; now emulates the whole machine ([project](https://github.com/gweslab/cerf)) | Beware of a foreign processor and pointer size. Neither is ours |
| Android | Programs used private system libraries; closing that took lists of exceptions and years ([namespaces](https://source.android.com/docs/core/permissions/namespaces_libraries)) | Never let an old program see our own insides by an unpromised road |

Not looked into further: ART, which compiles bytecode; none of these
programs is any.

## 6. What things cost here

| What | Cost | Where measured |
|---|---|---|
| A message to another process and back | 27.6 us | X51v, [perf.md](../perf.md) |
| A thread switch | 12 to 14 us | X51v, perf.md |
| A call through the kernel into another protection domain and back | 1.15 us | X51v, [app-processes.md](../design/app-processes.md) |
| A call from a program into a library beside it | under 0.1 us | estimate: one load and one jump |
| Filling 64 KiB of ordinary memory | 172 us | X51v under Windows Mobile, [2700g.md](../hw/2700g.md) |
| The CPU filling the whole screen in the 2700G's memory | 18.9 ms | same |
| Windows Mobile's GDI filling the whole screen, by the 2700G | 3.0 ms | same |

Three things follow.

1. **A list redrawn as 80 small GDI calls** (a model: 12 rows of 6 or 7) costs
   2.2 ms in messages if a window server draws it, 92 us through the kernel,
   and one message if the drawing is done beside the program.
2. **27.6 us of filling ordinary memory is about 10 KB, 5,200 pixels at 16
   bits.** Any drawing smaller than about 72 x 72 is finished sooner beside
   the program than the request alone would take, however fast the other side.
3. **A whole 480 x 640 screen at 16 bits is about 1.6 ms of filling in
   ordinary memory** (worked out from the same figure), less than Windows
   Mobile's 2700G fill and a twelfth of the CPU writing to the 2700G. So an
   old program should draw in ordinary memory, and only what changed should
   go across, once a frame.

**The table of functions, tried at the titles' real size** (551 entries,
a PC build, 2026-12-25): 6,612 bytes, no name left in the image, built in 4
seconds; the names alone are 28,475 bytes (17,810 with shared beginnings cut,
9,447 packed).

## 7. What this doesn't show

- **The titles are games.** A calculator and a text editor, the phase's own
  exit, aren't among them, so windows, menus and dialogs are under-counted
  (R1121).
- Which imports are really called, and in what order: only running tells.
- No .NET program, no Today plug-in (R665), no program marked for a system newer than 4.20.
- Costs marked estimate or worked out, on the X51v.
