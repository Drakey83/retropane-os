# X51v serial port, infrared port and dock attachments

> **Source:** (D) Windows Mobile's `serial32.dll` and `peripheral.dll` (A08
> ROM), read from their code 2026-12-25; facts only. Not yet run by us, except
> the serial port as the loader's log.

## Infrared

| Fact | Value | Confidence |
|---|---|---|
| Controller | STUART, `0x40700000`; clock `CKEN` bit 5; SYSINTR 25 | confirmed (the interrupt table) |
| Receive, send | GPIO46 (function 2), GPIO47 (function 1) | likely (code) |
| **The transceiver's shutdown** | **GPIO81: high = off, low = on**; pulsed high before it is turned on | likely (code) |
| **The pulses** (the select register, offset `0x20`) | bits 2 and 4 set, bit 3 clear: 1.6 us pulses sent, received light read as low, light sent as high | likely (code) |
| Which way | bit 1 to hear, bit 0 to send, one at a time; the unit's enable (offset `0x04` bit 6) off while they change | likely (code) |
| Speeds | the slow standard only (up to 115,200 baud); the fast controller isn't used | likely (code) |

While a transfer runs Dell holds the CPU's speed up for 5 s at a time.

**Ours (2026-12-25, R740), not in the OS yet:** `drivers/pxa-uart/src/sir.rs`
is the port, `services/ir` the link and what a beam carries. Two devices run
against each other in tests, through a simulated line with the port's 64-byte
FIFOs and byte times: found and linked in 1.1 s, then 9,808 bytes a second of the
line's 11,520; with one byte in 3,000 hurt nothing was lost or doubled. **Those
are the test's figures, not a device's.** Two values wait for the X51v: the
rest the part needs after sending (10 ms said, the standard's most) and the
bytes it needs to settle (5). A run needs a second device with infrared.

Infrared proves nothing about who sends, so it only takes a file the
decision is yes to, and never lets the other device browse.

**For us:** an unused infrared part still draws current, so its shutdown line
belongs in our start-up. **Windows Mobile hands over with it on (P):** GPIO81
is an output at 0 in every saved log. The OS switches it off at its start
(R740); what that saves is for the battery run to measure.

## Which attachment is on

`peripheral.dll`'s only job. GPIO86 and GPIO87, both edges (SYSINTR 34):

| GPIO86 | GPIO87 | Attachment |
|---|---|---|
| 1 | 1 | none |
| 1 | 0 | a serial cradle |
| 0 | 1 | a snap-on keyboard |
| 0 | 0 | a debug cable (an X50v in its USB cradle read this) |

Read in the 48 saved logs that hold `GPLR2` (`local/cardlog`, counted
2026-12-26): of the X51v's 47, both low in 44 and both high in 3 (loader-0001,
-0005, -0007); the X50v's one, both high | P. What was attached in each isn't
written down; that both low is its USB dock is likely, not proven. GPIO81 is an
output at 0, function 0, in all 48 | P.

It waits 5 ms for the lines to settle and 50 ms more before it believes them.
For the serial cradle and the keyboard it then sets CPLD `0x14` bit 2
(`0x0004`), and clears it otherwise; `serial32` does the same when exactly one
of the lines is high. So that bit switches the serial port to the connector.

## The serial port

FFUART (`CKEN` bit 6, SYSINTR 19). CPLD `0x04` bit 9 (`0x0200`) is the
cradle's connect line (SYSINTR 37): Dell starts ActiveSync on it, after up to
2 s.

Dell's driver sets the pins of the Bluetooth port and never the FFUART's own:
those are as the bootloader left them. The first run has to read them back
before the port is used.

**Ours (2026-12-25, R740), not in the OS yet:** `drivers/pxa-uart/src/dock.rs`
is the port, `Cpld::set_dock_port` the switch, and `lib/cradle` the link, the
same code for both ends. It carries the stream of bytes the USB cable's link
carries now, so LegacySync's own conversation goes over either. It meets at
115,200 baud and climbs to what both ends and the cable manage. In tests against
a simulated line with 8 ms each way: 58,394 bytes a second each way at once at
921,600 baud and 7,411 at 115,200, half the bytes being ones sent as two; one
byte in 1,000 spoilt lost and doubled nothing. **The test's figures, not a
device's.** To build: the boot log off this port while a cradle is on, the link
in the shell beside the USB one, and LegacySync opening a COM port.

**How it joins (worked out 2026-12-28, not built):** the shell uses its USB port in six places, all in
`relay_pass` and the link's state beside it: poll, configured, open, read, write. One small cable in front of
them, USB or the cradle's `Link` over `DockPort`, is the whole of the X51v's side. It opens when the dock's
lines have settled on a serial cradle, in `RP_TODAY_DOCK_PORT` builds only until `rp-boardbit` has shown
the port's switch, and closes with its clock off when the cradle goes. The link's 9 KB come from the RAM
pool, not the image's zeroed RAM. On the PC, the program that answers the USB port runs the same `lib/cradle`
over a COM port.
