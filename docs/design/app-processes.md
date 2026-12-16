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
- **P5. Memory by need.** An app's image and data in its own kernel slot
  (ADR-0016's native slots) in place of a fixed 320 KiB: pages given as
  touched, idle apps' pages compressed, then to a card (R814); the number
  of apps no longer fixed by the image.
- **P6. Drivers into their hosts** (ADR-0016 decision 5).

Proof for P4 on the X51v: every app opened, used and left by the replay; a
faulty test app and one that writes outside itself both closed with the OS
running on; a call's cost in microseconds; memory free with all open.
