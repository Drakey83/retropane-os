# The ROM's drivers for things this X51v doesn't have

Stock Windows CE parts in Dell's ROM, not Dell's own work: read from their code
(A08 ROM, 2026-12-25, R740) only as far as their job needs. D (code), high.

## Bluetooth on a card (`bthuart.dll`, `bthcsr.dll`)

- Both open the serial port the registry names (`COM1:` if none) at its speed
  (115,200 if none), eight bits, no parity, one stop, RTS and CTS.
- `bthuart.dll` is the plain serial transport the Bluetooth standard calls H4:
  one byte says what follows (1 command, 2 data, 3 voice, 4 event), then the
  packet. The built-in radio uses the same plus sleep ([bluetooth.md](bluetooth.md)).
- `bthcsr.dll` is BCSP, the CSR chips' own: packets framed by `0xC0`, with
  `0xC0` sent as `0xDB 0xDC` and `0xDB` as `0xDB 0xDD`, numbered and answered,
  voice in packets of a size and number the registry sets.
- Ours (`drivers/cf-serial/src/radio.rs`, 2026-12-25): both, on a CompactFlash
  serial card, and no registry: the card is asked each way (the standard's reset,
  then BCSP's start word, at 115,200, 57,600 and 38,400 baud, with and without an
  even parity bit) until one answers, 4.5 s at most. Tested against simulated
  radios only. To do: the Bluetooth service names the built-in radio's port as
  its own; it has to take either.

## Infrared's slow standard (`irsir.dll`)

- The link the fast port falls back to: any COM port the registry names, always
  begun at **9,600 baud**, then the fastest both ends and the port can do.
- A packet starts with `0xC0` and ends with `0xC1`; those two and `0x7D` inside
  it are sent as `0x7D` and the byte with bit 5 turned over.
- A registry value picks one of two transceivers, each with its own way to set
  the speed; the port's own settable speeds are masked in.
- The packets themselves are the infrared standard's ([serial.md](serial.md)
  has the port and its power pin). Ours: missing (R740); both ends of the
  beaming would be ours to write.

## Serial over the USB cable (`SerialUSBFn.dll`)

- The device as a serial port to the PC, ActiveSync's older link. Its vendor,
  product, version and serial number come from the registry; with no serial
  number set it makes one from the device's own ID, and with none it says so
  in the descriptor. Its two control lines change over when
  the port's buffer is three quarters full. Ours: our cable link is itself a
  serial port to the PC ([udc.md](udc.md)).
- To the PC it is one interface of the maker's own kind (class, subclass and
  protocol all `0xFF`) with two 64-byte bulk pipes, and in two of its four
  descriptions an interrupt pipe (`0x83`) as well; self-powered, asking the
  cable for no current. A PC needs ActiveSync's driver for that; the standard
  serial class ours uses needs none (read 2026-12-25).

## SDIO, modem and network cards (`sdbus.dll`, `serial.dll`, `ne2000.dll`)

- `sdbus.dll` looks for a card's driver by maker and card number, then by
  function, then by class: `MANF-xxxx-CARDID-xxxx-FUNC-n`, then the classes MMC,
  SDIO and SD memory. A registry value lets a card's interrupt wake the device.
- **An SD slot's card, in Dell's order** (`sdbus.dll`, read 2026-12-25): half a
  second after it goes in, 100 kHz and command 5. An answer means an SDIO card,
  with its number of functions in bits 6-4 of the answer's top byte and bit 3
  set when it holds storage too. Command 5 again with the voltage until the card
  says ready (every 2 ms, for up to 2 s, both in the registry), then command 3
  for its address and command 7 to choose it. No answer means storage or MMC.
- After a sleep it first resets the SDIO side: command 52 writing 8 to the
  card's register 6.
- It reads registers 0 (version), 1, 8 (what the card can do) and 9-11 (where
  its description is), the maker and card number (kind `0x20`) and each
  function's block sizes (kind `0x22`). Four data lines are chosen by register
  7 bit 1, the pull-up on the card's own detect line is turned off by its bit 7,
  and a slow card (register 8 bit 6) stays at 400 kHz; others get 25 MHz.
- **A modem or serial card** (`serial.dll`): a card whose serial
  function describes more than its serial part (kind `0x22`, first byte not 0)
  is a modem, any other a plain port. Its I/O is at
  `0x2E8`, `0x3E8`, `0x2F8` or `0x3F8`, tried in that order, first at 3.0 to
  3.3 V, then at any voltage. It waits 300 ms after the card is set up
  (`ResetDelay`), and has a setting (`NoScratchPad`) for parts with no spare
  register, which its own check needs.
- **A network card** (`ne2000.dll`): I/O at `0x300`, `0x320`, `0x340` or `0x360`
  with 32 registers, a DP8390. It waits 2 s to see it stopped, takes the address
  only from the card's small memory with Novell's mark (`WW`, or `BB` for an
  8-bit card), has 16 KB at `0x4000` (12 pages out, the rest the ring), and
  sleeps 2 ms at every overflow. Up to eight group addresses through the chip's
  filter, worked out by a checksum each time.

**Ours** (`drivers/cf-serial`, R740): both kinds by the card's own description.
Any I/O place it names will do, the network address is read from the description
or the small memory, a serial part without a spare register is taken, and
nothing sleeps. SDIO cards: not built; the system runs from the SD slot until
it is installed in flash, so such a card has nowhere to go before. No such card is here, so none of it has
met one; whoever joins it to the slot gives a serial card its 300 ms.
