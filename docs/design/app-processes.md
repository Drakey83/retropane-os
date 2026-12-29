# Each app its own process (O5)

2026-12-16. Part of the work order's second item (multitasking and
structure), before speed, Spotify and Half-Life. Carries out ADR-0016 for
the core apps; paging whole apps (R814) and installed Windows Mobile
programs build on it.

## What we have

- Each app is its own crate and its own PE file, read into its own slot
  and kept warm there (`rp_today::program`, R779 M5).
- It runs **inside the shell**: `rt::call_program` calls its entry in the
  shell's address space and CPU mode, and gets back a `&mut dyn Program`
  the shell then calls directly. A fault is caught (`rp_app::guard`,
  R694); a wild write that does not fault can damage the shell, another
  app or the kernel (quality audit C99).
- What passes each way: `Ctx` (fonts, look, clock, forecast, clipboard),
  the `Frame` the app draws into, the picture store (`Pics`), the
  organizer's store (`cx.pim`), and about 30 `Program` methods. All of
  it goes through one place, `Guarded`.

## What others do (findings)

- Windows CE: a process is a 32 MB slot; calls into GWES migrate the
  thread, pointers are mapped by hand, any process could read any slot.
- Linux, Android, iOS: an address space each, buffers shared by remapping.
  On this CPU that flushes a virtually tagged cache on each switch, or
  keeps two addresses for one page, which go stale against each other.

## Ours: one address, two rights

The same memory has the same address for the shell and the app, and the
CPU's rights decide who may touch it. Nothing is mapped twice, so nothing
in the cache goes stale and nothing is flushed on a call: entering an app
is a mode change and a domain register write. Why it wins: CE's cheap
call, with protection CE never had, and no copy of a drawn frame.

While an app runs (CPU user mode):

| Memory | The app's right |
|---|---|
| Its own code and constants | read, run |
| Its own data, its stack, the call page, the frame it draws | read, write |
| The shell's code and constants (fonts, glass art, images) | read |
| The pictures apps own | read, write (not the shell's pictures) |
| The organizer's store | read, write, only for the apps granted it |
| Every other app, the shell's data, the kernel, every device | none |

A call is an operation number and its arguments in the call page; the
app's side answers it from its own `Program`, so the apps' code stays as
it is. What an app hands back is checked before the shell uses it: text
must lie inside the app's own image, and a frame's pictures, fonts and
images must be ones it may name.

## Steps, each proven before the next

- **P1. The call as a message.** Operations and answers for every
  `Program` method, the app's side (`serve`) and the shell's side, behind
  `Guarded`. Host tests: each method gives the same answer through a
  message as called directly; a bad answer is refused. The apps still
  run in the shell's mode.
- **P2. User mode on the shell's thread.** The kernel enters an app's
  code in user mode on the loop's own thread and comes back by a system
  call, or with "faulted". The alarm, sound and storage threads still
  preempt it. A test program that writes to the shell must be stopped.
- **P3. The rights.** The table above: app slots, the call page and the
  frame on pages of their own; the picture store's and the clipboard's
  changes asked of the shell, never written by the app.
- **P4. Every core app across**, one at a time, then the old path removed
  (audit C99 closed). The motion verdict beside the last run's: the wall
  may cost no movement its target.
- **P5. Memory by need.** Each app a megabyte of addresses that is always
  its own ("a room", `kernel/os/src/target/rooms.rs`, from `0x80000000`,
  64 of them), with only the pages its file asks for under it, taken from
  free memory when it opens and given back when it goes. Before, nine apps
  and the desktop each held 320 KiB of the shell's memory for good, open or
  not, and a tenth app had nowhere to go.
  - **One address, as P3's:** an app is at its room's address whether it is
    open, warm, put away or back again, so nothing in it is ever moved and a
    switch changes rights only. 64 KiB pages where memory lies together, so
    the code and data of an app take a few of the CPU's 32 TLB entries.
  - **The file is read into one buffer** (the press's read ahead too), then
    laid out into the room a page at a time: a press no longer reads over
    what another app left in its slot.
  - **Put away whole, only when memory is short** (R814): the warm app
    opened longest ago is compressed into the store its pictures already go
    to (`Frozen::put_memory`), so the card tier (R788: copied while idle,
    CF before SD) takes it with them, and it comes back in one go before its
    first frame. A card only adds room: with none, the store in RAM holds
    what it can and then the app left longest ago opens fresh.
    Linux pages 4 KB at a time, so an app coming back faults its way in from
    the card, a seek each; Windows Mobile closed it.
  - **Why not pages given as touched:** an app's zeroed RAM is most of what
    it might not touch, and it compresses to almost nothing when put away;
    a fault a page in its first frames would be paid by every opening.
  - **Game Mode:** the open app and the desktop are put away before a game
    and brought back after it; the warm ones are let go, as before.
- **P6. Drivers into their hosts** (ADR-0016 decision 5). Designed
  2026-12-17, below ("P6: a host is a domain").

### Closing what is shared, and reading (2026-12-16)

What others do (findings): Windows Mobile let any program read and write
any other's memory; a desktop system gives each process a copy of, or a
window on, every shared thing, through a server that copies both ways.
Ours keeps one address for both sides, hands over only plain bytes that
are checked, and opens a picture's own pages only while the app paints it.

1. **Pictures are asked for.** `alloc`, `free`, `renew`, `write` and `read`
   become system calls the shell answers for the calling app's own pictures.
   A picture's pages are opened to the app for the length of its painting
   (no copy of the pixels), so a program's slots start on pages of their
   own. The store's handles and the frozen store become the shell's alone.
2. **A call carries what the app needs, by value:** the clock, the look,
   the forecast, the settings and the clipboard, in the call page. The app
   makes its own `Ctx` from them and keeps its own rounded shapes. The
   clipboard comes back as bytes, checked.
3. **An app draws on a sheet of its own.** The shell takes the sheet's
   commands as checked bytes: a font must be one of the shell's five (or
   its glowing twin), a glass panel one of the look's, an image or art of
   the app's own whole inside its read-only part. An app's code and
   constants are read-only to itself too, so nothing checked can change
   after.
4. **The organizer's index** is open only to the five apps that keep
   records, and what they leave in it is checked before the shell uses it;
   Pages and Classic, which show appointments, may read it.
5. **Reading closed:** RAM is the kernel's alone by default. An app may
   read the OS's code and constants (no secret is in them), its own slot,
   the call page, the look's glass art, and what it was granted. The rest
   (the shell's state, keys, Wi-Fi's password, other apps, the network's
   buffers) faults.

Proof: the wall test gains a read of the shell's data, of another app's
slot and of the kernel's; a sheet with a font, an image and a panel that
aren't the app's is refused on the PC and in the emulator; the motion
verdict beside the last run's.

### As built

- **The call (P1):** `apps/api/src/call.rs` (`Op`, `Answer`, `serve`) and
  `wire.rs` (an answer as at most 128 checked bytes: a number no case has,
  a length past its end or a question not on the list is refused).
- **The mode (P2):** `kernel/os/src/target/app.rs`. `call_app` enters user
  mode on the shell's own thread and comes back by `SYS_RETURN`; an abort,
  a bad instruction or a panic ends the call, not the OS. An app has no
  other system call: a game's are refused.
- **The rights (P3, first half):** `PageTables::protect_exact` changes the
  rights of exactly the pages asked inside RAM mapped by the megabyte,
  splitting only where a part's edge falls. All RAM is read-only to an app
  but its own slot, its stack and answer room, and what the shell lends
  every app. A slot's rights change only when another app is called, so a
  call itself does no page table work. Around a game all of it is taken
  down and put back after.
- **Nothing of the shell's is in an app's hands (P3, second half):**
  - *A call is made in a room of the app's own* (`rp_app::call::Room`): the
    clock, look, forecast, settings and clipboard are copied in, the answer,
    the clipboard and five numbers for the organizer come out checked. The
    room, the stack and the opening record are zeroed when another app is
    called.
  - *Drawing* goes on the app's own frame and comes back as bytes
    (`rp_app::sheet`): a font is one of the five by number, a glass panel
    one of the look's, a clip is cut to the area the app was given (it can't
    draw over the bars), and anything else ends the app. No app has an image
    of its own, so one is refused outright.
  - *Pictures, and the settings of an app that isn't given the organizer*
    (Settings, Music), are asked for by one system call (`SYS_APP`),
    answered for the calling app's own alone. A picture's pages are opened
    for the length of its painting; nothing is copied. Each program's
    picture starts on its own page (about 200 KB of the pool).
  - *The organizer's records* are open to the five apps that keep some, and
    to Pages to read. The shell's own index, lock and counters stay the
    shell's. When an app dies with them open, nothing more is written and
    they are read from the card again.
- **Reading closed:** RAM is the kernel's alone until a part is opened
  (`rp_kernel_os::app_may`): the OS's code and constants (`__data_start` on
  a page of its own), the glass's art, the app's slot (its code and
  constants to read only), the room, and what is open for a moment.

- **The image leaves Game Mode its megabyte (P5's first piece):** a game's
  file is read into the last megabyte before the loader, and its swap is
  staged there, so the OS's image must end below 0xA8300000. The wall's
  stack and lent pages took it 30,864 B past, and the emulator said for
  Half-Life (2026-12-16, never committed or loaded on the X51v). The song
  decoders (248,840 B) moved from the image's zeroed RAM to the RAM pool,
  and the size check now refuses an image that takes the megabyte.
  `r642-tls-station` joined it the same day: 85,208 B past with TLS's code
  in, so the stations' buffers and the card's kept sectors (102 KB) went to
  the RAM pool and Bluetooth's state (20 KB) to its own scratch, and the
  image ends 42,352 B under the line.

**First half, in the emulator (2026-12-16):**
`emu-today-wall` passes: an app writes its own memory, and its writes to the
page after its own, the OS's code, a device and an empty address, a bad
instruction and a jump to a device are each stopped with the OS up after.
`emu-apps`: the seven programs with a Start row opened behind the wall,
pixel-exact. `emu-happy`: Wireless from Settings, Classic, and the real
Half-Life in Game Mode and back to the same Classic screen (the wall down
for the game and up after). The emulator's times are not the X51v's.

**First half, on the X51v (2026-12-16, `o5-wall-dev`, card log 0121):** every
break-out stopped with the OS up; 1,000 calls in 1,153 us, so 1.15 us a
call; the wall put up in 242 us. **The motion replay crashed** (`today-0117-wall`,
card log 0120): Music was closed for a write it wasn't allowed (saving its
settings into the organizer's records, which the first half had made
read-only to it; Settings had the same fault waiting), and the lock it held
in the shell's shared memory stayed taken, so the shell stopped at its next
look at the reminders. Both belong to what was still shared: a settings
request replaces the write, and an app holds no lock of the shell's any
more. Never in a kit.

**What the wall cost, and where (2026-12-16):** the same replay on the X51v
the same morning, the version before the wall (card log 0124) and with it
(0125):

| | Before | With the wall |
|---|---|---|
| Opening, median | 50.6 fps | 38.4 fps |
| Under the finger, median | 50.2 fps | 44.1 fps |
| Shell's frame, cycles (0127, 0126: profiled) | 1,952,676 | 2,440,485 |
| Its data cache misses, a 1,000 instructions | 7 | 11 |
| Its data TLB misses, a 1,000 instructions | 0 | 0 |

The split megabytes were suspected first and are not it: the TLB misses
stayed at 0, and the shell's own screens kept their CPU time a frame (488 us
and 500 us). The cost is in the frames that ask an app. A part of it, the
list's compose under Calendar's drag (about 1.1 ms more a frame, its code
the same), is not explained yet.

**One answer sheet a call (`call::Face`):** the shell asked an app its title,
softkeys, keyboard, accent and four more questions one at a time, each a
crossing with its own room made ready. Windows CE's and Android's answer to
many small calls is to make each one cheaper. Ours makes none: only a call
can change those answers, so every call brings all of them back, checked, and
the shell answers itself from them until the next. The records a call points
at are made only for the three calls that point at any, and a drawing's
commands cross in whole pieces. On the X51v (card log 0128, profiled, against
0126 with the wall and 0127 before it): openings' median 50.7 fps (36.9 and
48.9), under the finger 47.8 (44.1 and 50.2), the shell's frame 2,182,407
cycles.

**Nothing to say, not asked again (`Guarded::poll`):** that run also counted
the calls: 1,663 drawings at 3,341 us each (the app's own work in them), and
223,243 others at 75 us each, 16.8 s in all. Those are the shell's questions
each pass (a card, network or map question, a sound, a change), nearly all
answered with nothing. What an app has to say changes only in a call, so one
that has said nothing twice running is left alone until its next other call.
On the X51v (card logs 0130 profiled, 0131 plain): 23,677 such calls, 4.4 s in
all (223,243 and 16.8 s before), and no faster under the finger: 48.2 fps, as
with the answer sheet alone (0129), 50.2 before the wall (0124); openings 47.9
(48.3, 50.6). Kept for the work it saves; what the drags still miss is
elsewhere, about 1 ms a frame while Calendar's list is composed.

**Turning from app to app costs a drag nothing (card log 0132, 2026-12-16):**
the 56 KB of shared stack and room wiped at each turn was suspected of the
~1 ms a frame still missing under the finger. Counted on the X51v, no turn
happens in a finger's movement (0 us a frame), and at most 172 us a frame in
an opening. The wipe stays; the missing time is elsewhere.

2026-12-16, told what the wall costs and what it is for.

Proof for P4 on the X51v: every app opened, used and left by the replay; a
faulty test app and one that writes outside itself both closed with the OS
running on; a call's cost in microseconds; memory free with all open.

## P6: a host is a domain (designed and P6a built 2026-12-17)

ADR-0016 decision 5: a driver host per class (storage, display and input,
audio, connectivity, power), a fault in one unable to reach another's
devices, each driver granted only its own windows, restarted when it fails.

**What others do (findings, to beat):**

- Windows Mobile 5: every stream driver in one process, `device.exe`, which
  could reach every device and every process; one bad driver took them all.
- Linux: drivers in the kernel, any of them able to write any register; an
  IOMMU guards only devices' own transfers, and only on large machines.
- MINIX 3, QNX, Fuchsia, seL4: each driver a user process, a message a
  request (MINIX 3 measured 5-10% of throughput for it), restarted by a
  supervisor. On this CPU each crossing would also be a cache flush or two
  addresses for one buffer (see "Ours: one address, two rights").

**What the X51v gives:** one MMU with 16 ARM domains, a domain a tag on each
megabyte, and a register (DACR) that opens or closes a domain in one write,
with no TLB or cache work. The PXA270 puts each peripheral in a megabyte of
its own (the card controller at `0x411`, the Bluetooth UART at `0x402`,
AC97 at `0x405`, the keypad at `0x415`, the PWMs at `0x40B`/`0x40C`), and
the 2700G's registers and the two PC Card sockets have theirs.

**Ours: a host is a domain, opened by its first touch.** Each class's
device megabytes are tagged with its domain (10-14) when the kernel maps
them, and every thread starts with them closed. A thread's first touch of a
class in a unit of work takes a domain fault; the abort handler reads the
domain from the fault's status register (no lookup of the address), opens
that one domain for that thread, and the touch runs again; the unit's end
closes it (the loop's, only as the core's voltage is about to go down, R659;
storage's piece, the sound thread's wake, the pen
thread's sample). Each thread's open hosts go with it through every switch
(a byte a thread). So every thread's use of every class is known, and from
P6b held to its grants: a wild pointer into another class's devices faults
instead of writing a register. A register touch costs nothing; an opening
costs one abort (a few us), a handful a frame.

*Tried first and measured:* the register handle (`Mmio`) opening its host on
its first touch, a check in every register access. It cost the OS image
44 KB of code (every access in every driver grew), past the megabyte Game
Mode needs, and a load and a branch on the 2D engine's hottest path; the
fault does the same job with no code in the access. The
2700G's memory (pictures, 63 MB) stays the shell's like RAM: its registers
are the host. Units every class shares stay the kernel's alone, as
ADR-0016 says of the clock unit: DMA, interrupts, the OS timer, GPIO, the
clocks, the power manager, the memory controller and the board's CPLD.

| Host | Domain | Devices (physical megabytes) |
|---|---|---|
| Storage | 10 | the SD/MMC controller (`0x411`); CF, socket 1 (`0x380`, `0x3C0`) |
| Display and input | 11 | the 2700G's registers (`0x0FF`), the LCD controller (`0x440`), the keypad (`0x415`), the SSPs (`0x410`, `0x417`, `0x419`: the touch screen's) |
| Audio | 12 | I2S (`0x404`), AC97 (`0x405`) |
| Connectivity | 13 | the UARTs (`0x401`, `0x402`, `0x407`), USB client and host (`0x406`, `0x4C0`), Wi-Fi, socket 0 (`0x280`, `0x2C0`) |
| Power | 14 | the PWMs (`0x40B`, `0x40C`: the backlight), I2C (`0x403`) |

Game Mode's processes keep domains 2-9 (a game is one process; the test
kernel keeps 2-14). A game's own grants are mapped in its own space, not
through these windows, so nothing of a game changes.

**Steps:**

- **P6a, permissive (built 2026-12-17):** the map, the fault opening a
  host for the thread, each thread's hosts kept through switches, closed at
  each unit's end. Any thread may open any host; each thread's first
  opening of each host is logged once (`hosts: thread <n> opened the
  <host> host, first at pc ..., address ...`; thread 255 an interrupt
  handler), so the kit's log is the table of grants P6b enforces. Proof:
  host tests (every megabyte of the map in one host at most, the shared
  units in none, each host's domain named back); the emulator's wall check
  touches the card controller's status register closed (one opening, named
  storage), again in the unit (none), and closed again (one); the kit's
  card log lists the openings. To fit, the kernel's page copy lost its 4 KB
  bounce page (the copy is straight, half the bytes moved).
- **P6b, grants (built 2026-12-17):** os-0043's log is the table (the
  kernel numbers the loop 1 and idle 2, helpers from 3 as spawned; 0 is the
  start before the threads): the start and the loop opened every host they
  drive (the loop's late refills and chime: audio and power); the sound
  thread (3) the connectivity host alone (the headset's radio, its UART's
  status at `0x40200014`); the storage worker (5) storage; the pen thread
  (6) display and input; the TLS worker none. Each helper is now granted as
  it is spawned (`shell_spawn`'s `grants`: sound audio and connectivity;
  storage storage; pen input; TLS nothing), the loop keeps every host, and
  an interrupt handler runs under the thread it cut. The emulator's wall
  check runs strict (a touch outside its grants refused, which would crash
  the run) and must log none; the X51v lets such a touch through, counts it
  and logs `hosts: OUTSIDE its grants: ...`, which the log grader fails, so
  a missed grant never stops the device and never goes unseen. Proof: host
  test (each grant holds its hosts and no other; none for no grant; an
  interrupt handler never outside), the emulator's wall check, the next
  kit's log.
- **P6b, restarted:** a touch outside its grants ends the driver's call instead of being let through; a
  host's call that faults fails, and its devices are set up again from their registers (as ADR-0016's
  backlight host showed), the OS running on. Waits on P6a's kit log (R847). *Built 2026-12-22, storage first
  (R847):* a helper's unit of work runs as a guarded call (`rt::guarded`, R694's, which already brought the
  stack, the callee-saved registers and the interrupt mask back on a fault) inside the value it works on
  (`ShellShared::with_guarded`): a fault in it, or a strict refusal of a touch outside its grants, ends that
  unit, the value and its mutex are given back (the frames that held them gone, so no `unsafe` outside the
  HAL), and the helper goes on. The guard was one record for the whole image, from before the shell had
  threads: a helper's fault while the loop's guarded app call was armed would have come back on the loop's
  stack in the helper's place. Each thread now keeps its own through every switch (`rt::guard_switch`, six
  words a thread, the first 16). The storage worker's piece is the first unit: the card handed back to the
  loop, the fault counted and logged (`hosts: the storage worker's piece ended by a fault`). *Others:* MINIX
  3 and QNX restart a faulting driver process from its start, which needs a process per driver and a message
  per request; ours ends only the unit that faulted, in place, with no crossing on the way in. Proof:
  `emu-today-wall` (strict) has the storage worker touch the display host once: refused, the piece ended,
  the OS on to the wall check's end. *Then the pen and sound threads:* the pen's sample is its unit
  (`TOUCH.with_guarded`; a fault reads as no pen that sample); the sound thread's wake holds two values, the
  player's parts and Bluetooth's state, and a guarded call inside another runs unguarded, so a fault in the
  headset's part would have left Bluetooth held for good. One call lends both instead
  (`Lend::with_guarded_and`, `ShellShared::with_guarded_and`: the second tried, never waited for, as
  before), both given back whatever ends the wake, the next wake 5 ms on. The wall check plants one touch
  outside each of the three helpers' hosts and wants each unit's ended line. Left: the X51v strict.
  *2026-12-25, what a stopped unit held (R847, R694; emulator only):* the storage worker's planted fault
  moved inside the player's lock, where a song's read runs, stopped the OS: the worker's unit ended, its
  lock stayed its own, the loop waited for it and the run limit ended the run (QEMU's exception trace). The
  wall check passed that run: it looked for its verdict and never for a crash after it; it does now.
  *Others:* Linux leaves an oopsed task's locks held; Rust's `std` poisons a mutex by unwinding, whose
  tables would cost the image its size; robust futexes write a list at every lock. Ours marks each hold with
  the guarded call it was taken in, in the word that already said held (`hal/pxa27x/src/held.rs`), and the
  scheduler gives back the mutexes a stopped unit took (`Scheduler::let_go`): taking and giving back cost
  what they did. A guarded call inside another is its own, a panic in one ends it as a fault does, and a
  fault in the scheduler's own code still starts the OS again. Each driver class's turn in the shell's loop
  is a guarded unit too (`rp_today::units`: Bluetooth, the battery, Wi-Fi, music, the chime, the PC link,
  the card), run again at once after a first fault, then after 0.1 s, 0.4 s... to a minute. *The freeze's
  own report:* the run limit's stack was the abort stack too, so each device its report touched wrote over
  it, and a strict helper's grants refused it the serial port; rp-today has an abort stack of its own (4
  KB), an image that takes aborts without one stops at start, and a report is held to no grants. Known
  limit: a `RefCell` borrowed by a stopped unit stays borrowed. *2026-12-28, still counted on the X51v,
  every helper thread guarded:* the secure-connection worker, the one helper with no guarded unit, has one:
  a connection a fault ends is a broken one (`hosts: the secure connection ended by a fault`), and the wall
  check plants its touch too. The film thread's turns were guarded from their start (ADR-0042); an end is
  now named in the log and planted too. Strict (a touch outside a thread's grants refused, that job ended,
  the OS running on) is decided and waits for a run of a kit with films and https radio that shows no
  `OUTSIDE` line. Left: a fault in the middle of a card transfer, and the device set up again after it.
- **P6c, each host's memory its own (picked
  2026-12-25, with no loss of speed; designed, not built).** Today a
  driver can no longer touch another class's devices, but a wild pointer in
  one can still write the shell's memory. P6c closes that.

  *Others:* Windows Mobile keeps every driver in one process and checks
  nothing. Linux and Windows run drivers inside the kernel. MINIX 3, QNX and
  Fuchsia give each driver a process and send it a message a request, and
  copy or map the data each time: 5-10% of MINIX 3's throughput, and on this
  CPU a cache flush or two addresses for one buffer as well.

  *Ours: one address space, a wall a class, one crossing a piece of work.*
  - **The wall.** A class's state and its stack move to pages of their own,
    in a megabyte tagged with the class's domain (the one its devices have).
    Its entry points run in user mode on the calling thread, as the apps do
    (`user::call_user`): the shell's pages are the kernel's alone, so the
    driver can't write them; its own domain is shut whenever an app runs, so
    an app can't reach the driver.
  - **The crossing** is the migrating call the apps have: 1.15 us on the
    X51v (2026-12-16). No thread switch, no message, no flush.
  - **The data is never copied to cross.** Buffers a class fills or empties
    all day (the card's kept sectors, a song's piece, the sound rings) live
    on pages it may reach for good. Any other buffer has its whole pages lent
    for the call; only a part page at either end goes through a page of the
    host's own.
  - **A fault** ends the call as it does now (`rt::guarded`): the caller gets
    an error, the host's memory is made afresh, the device set up again.
  - **A game pays nothing.** It has its own card and sound drivers in its own
    program; the walls go down with the apps' wall before it starts and up
    after it. Its file is read before that, in whole runs.

  *Where the crossings are (batched from the start):*

  | Class | One crossing is | Never |
  |---|---|---|
  | SD card | one read or write of a run of sectors | a sector, a register |
  | Screen, touch | one drawing list; one pen sample | a rectangle |
  | Audio | one refill of the ring | a sample, a descriptor |
  | Wi-Fi, Bluetooth, USB | one turn of the loop or of the sound thread | a frame, a byte |
  | Power | one reading | a register |

  *Cost, worked out from the build of 2026-12-25 (not measured):* 71-107 KB:
  stacks 36 (one a class, two where the loop and a helper thread may both be
  inside: a shared one would have the sound thread wait), page tables 5, page
  rounding 10-20, shared parts 5-16, code 15-30. The code is won back
  elsewhere: kit 20's size is the ceiling. (ADR-0016's 64 KB a host was a
  process each.)

  *What it does not stop:* a wrong address given to the DMA controller. The
  kernel keeps that controller, and checks a class's transfers against its
  own and its lent pages when the class that uses it is walled; the shell's
  SD card driver uses none.

  *The gate:* openings, scrolling, card reads and
  sound no slower than the same commit built without the wall
  (`RP_TODAY_CARD_WALL=0`), each measured twice a build, a difference counted
  when it is larger than the two runs of one build differ. The apps' wall is
  the warning: its first form took openings from 50.6 to 38.4 fps, and only
  fewer crossings won them back.
  1. The emulator: crossings a frame in the motion replay, and instructions a
     card read of 512 B, 8 KB and 64 KB, with the wall and without.
  2. The X51v, the user there: the four things above.
  3. Slower, and batching does not win it back: stopped, and the user is told.

  *Steps:* (1) the price of lending pages measured first, as nothing here has
  measured it, and it decides which buffers live with the card for good;
  (2) the SD card class alone, behind the flag; (3) the gate; (4) only then
  the other four, each with its own gate.
