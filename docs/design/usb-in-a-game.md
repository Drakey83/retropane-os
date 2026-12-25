# A USB keyboard, mouse or controller inside a game

**Status: DRAFT, 2026-12-25, for the owner.** He ruled that day that a USB
keyboard works in a game ("B"). No code. It waits on the X51v's first USB
host runs too (R1121): until the connector has changed hands there once,
there is nothing to hand over.

## In plain words

When a game starts, the OS puts the USB devices to sleep for a moment,
writes down where they are, and gives that note to the game. The game wakes
them and reads them itself. When it ends, the same happens backwards. The
keyboard is never set up again, so it works from the game's first frame.

## Rule 0

- **What others do:** Windows Mobile has no USB host on the X51v. Linux,
  Windows and consoles keep the whole USB system running beside the game.
- **Our limits:** Game Mode freezes the OS, and the USB controller writes
  into memory by itself (a counter every millisecond, and each report), so
  it can't be left running into frozen memory.
- **Our own precedent:** a Bluetooth controller goes to a game as a 24-byte
  note (`rp_bt::padover`, R925). This is the same idea for USB.
- **Why ours wins:** no USB system in the game's memory, no second set-up,
  no wait at the start.

## How

1. The OS lets go of every key held, then puts the bus to sleep
   (`HcControl` USBSuspend: the controller writes no memory from there).
   Devices keep their address and set-up while asleep: USB's own rule.
2. The note, for each keyboard, mouse or controller: its address, endpoint,
   packet size, how often it is read, whose turn the next packet is (the
   data toggle), and a controller's button map (the 24 bytes above).
   At most 6 devices, about 240 bytes in all.
3. The runner gives the controller a room of its own in the game's memory
   (the driver's, about 6 KB with the reports' batches), wakes the bus
   (20 ms, then 10 ms, while the game loads) and reads the same endpoints.
4. Out again: keys let go, asleep, the note with the new toggles back, the
   OS's own room again. If the note doesn't check out, or a device doesn't
   answer, the OS sets it up afresh, as when plugged in.
5. The hang guard and Power held 3 s don't change. The OS resets the
   controller first if a game died with it running.

**What the game gets:** keys by their place on the keyboard (WASD stays
WASD on a French keyboard), the mouse's movement and buttons, a
controller's whole state, in the calls the runner already gives ports.

## Cost

| | Bytes |
|---|---|
| The OS image, resident | the note's code only, about 1 to 2 KB (estimate); nothing in a normal image until USB host is on |
| The game's memory | about 6 KB of room and 5 to 8 KB of code (estimate) |
| Game Mode's line (`IMAGE_TAIL`) | not touched: nothing in zeroed RAM; checked by the build as today |
| Time | about 30 ms, inside the game's loading |

## The owner's choice

**A device pulled out during a game:**
- **A (my pick):** it stays gone until the game ends, then the OS finds it
  again. Small: the numbers above.
- **B:** it can come back, or a new one be plugged in, during the game. The
  game then carries the whole USB system: at least 58 KB of code (the test
  image's growth, 2026-12-25; that image also leaves out Weather's network
  code, so the true figure is higher) and 14 KB of memory more, out of the game's own.

## Steps

1. The driver sleeps and wakes a bus, and writes and reads the note: PC
   tests, with the model checking that nothing is written while asleep.
2. The runner's side, and the calls to the ports.
3. The emulator: a game started and left with a keyboard held.
4. The X51v, after R1121's own steps, the owner there.
