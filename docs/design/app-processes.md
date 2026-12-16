# Each app its own process (O5)

The owner, 2026-12-16: "ok we need to get that extra structural work done
probably for multitasking too don't we, I asked for all the apps to
structurally be separate full individual apps for a while now". Part of
his work order's second item (multitasking and structure), before speed,
Spotify and Half-Life. Carries out ADR-0016 for the core apps; paging
whole apps (R814) and installed Windows Mobile programs build on it.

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
- **P6. Drivers into their hosts** (ADR-0016 decision 5).

### Closing what is shared, and reading (the owner, 2026-12-16: "close those 2 up")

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

- **The image leaves Game Mode its megabyte (P5's first piece):** a
  game's file is read into the last megabyte before the loader, and its
  swap is staged there, so the OS's image must end below 0xA8300000. The
  wall's stack and lent pages took it 30,864 B past, and the emulator said
  "no file on the card" for Half-Life (2026-12-16, never committed or
  loaded on the X51v). The song decoders (248,840 B) moved from the image's
  zeroed RAM to the RAM pool, and the size check now refuses an image that
  takes the megabyte. `r642-tls-station` joined it the same day: 85,208 B
  past with TLS's code in, so the stations' buffers and the card's kept
  sectors (102 KB) went to the RAM pool and Bluetooth's state (20 KB) to its
  own scratch, and the image ends 42,352 B under the line.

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
that has said "nothing" twice running is left alone until its next other
call. On the X51v (card logs 0130 profiled, 0131 plain): 23,677 such calls,
4.4 s in all (223,243 and 16.8 s before), and no faster under the finger: 48.2
fps, as with the answer sheet alone (0129), 50.2 before the wall (0124);
openings 47.9 (48.3, 50.6). Kept for the work it saves; what the drags still
miss is elsewhere, about 1 ms a frame while Calendar's list is composed.

**Turning from app to app costs a drag nothing (card log 0132, 2026-12-16):**
the 56 KB of shared stack and room wiped at each turn was suspected of the
~1 ms a frame still missing under the finger. Counted on the X51v, no turn
happens in a finger's movement (0 us a frame), and at most 172 us a frame in
an opening. The wipe stays; the missing time is elsewhere.

The owner, 2026-12-16, told what the wall costs and what it is for: "ok keep
it".

Proof for P4 on the X51v: every app opened, used and left by the replay; a
faulty test app and one that writes outside itself both closed with the OS
running on; a call's cost in microseconds; memory free with all open.
