# X51v USB host (the PXA27x's OHCI controller): keyboards, mice, controllers

*2026-12-25. Built and tested on the PC and in the emulator only: **no part
of this has run on an X51v**. Off in every normal image
(`RP_TODAY_USB_HOST` builds one with it). Design:
[ADR-0033](../adr/0033-keyboards-mice-headsets.md) R4. The connector's
device side: [udc.md](udc.md).*

## Facts

| Fact | Confidence | Evidence |
|---|---|---|
| The controller is OHCI 1.0a at `0x4C000000`, three root ports, its PXA registers from `+0x60` (`UHCHR` `+0x64`) | confirmed (its reset and port 2's reset, by the loader) | udc.md T4; memory-map.md |
| Its clock is `CKEN` bit 10; its interrupt is the PIC's source 3 | bit 10 confirmed; source 3 a claim (Linux's list), emulator-proven | 2700g.md's `CKEN` runs; `emu-today-usb` |
| Root port 2 shares the sync connector's transceiver: `UP2OCR.HXS` = 1 gives it to the host | confirmed | udc.md T4 (the loader's unplug) |
| **The X51v's D+ pull-up is hard-wired**, so with `HXS` = 1 and nothing plugged in, port 2 reads "connected, full speed" | likely (follows from udc.md's fixed pull-up; not read with `HXS` = 1 yet) | udc.md |
| Therefore a low-speed device (most wired keyboards and mice pull D- up) plugged in **directly** puts both lines high, which is no legal state; behind a hub it is the hub's port that sees it | expected | follows from the row above |
| GPIO88 and GPIO89, the host power pins in Intel's list, are the charger's and Wi-Fi's reset on the X51v: **never given their USB function**. The driver sets "no power switching" and touches no GPIO | confirmed (their use) | battery.md, acx100.md |
| Windows Mobile's USB host driver | **none in the X51v's ROM** (no OHCI or USB host program among its 510, no registry key; read 2026-12-25), so no Dell code can say how the port is powered | the ROM |
| Whether the connector carries 5 V out (VBUS) | **unknown** | ADR-0033 P-S0: the user, with a multimeter |

## How ours works, and what it beats

What Linux's and Microsoft's drivers do was read as a finding only.

| Part | The usual way | Ours | Why |
|---|---|---|---|
| Is something there? | The root port's "connected" bit | **An answer means there, silence means gone**: the first descriptor asked for while empty (every second), a status asked for while in use | The bit is stuck at 1 by the board's own pull-up; a driver that trusts it enumerates nothing for ever and never sees an unplug |
| Descriptors in RAM | Uncached memory for all of it | Cached memory with one rule: **the CPU never writes a cache line the controller may be using**. The test model panics on a breach | Reading a report from uncached SDRAM costs the bus each word; and the rule is checked, not hoped for |
| Interrupt endpoints | A tree of 63 placeholder descriptors walked every frame | No placeholders: the real endpoints chained straight from the 32 frame heads, each put in the least loaded phase, refused past 900 us of a frame | Each placeholder is a 16-byte SDRAM read 1,000 times a second for nothing |
| Reports | One transfer queued; the next after the interrupt is handled | A batch of 7 queued per endpoint | A 30 ms frame of the shell loses no mouse motion |
| A held key | The device's own idle repeats | `SET_IDLE` 0: a report only on a change; repeats come from our clock | No wake-ups while a key is held |
| Names | Three strings read from each device | None read | Strings are the slowest, least tested part of cheap devices, and nothing shows them yet |

**Enumeration** has three tries, each different: 8 bytes first at full
patience; then 64 bytes with a second reset (Windows' order, for devices
that only know it); then slowly. A device that fails all three is left
alone until it is replugged or 10 s pass, so one bad device can't hold the
bus. Everything read from a device is bounded: configuration 1 KB, 8
devices, 6 interfaces with reports, the first 7 ports of a hub.

**The RAM:** the room and state together are about 20 KB, carved from the
pool in an image built with it, and nothing in a normal one.

**Files:** `drivers/pxa-uhc` (controller, schedule, the port's role; the
model the tests use), `services/usbhost` (enumeration, hubs, HID),
`services/hid` (reports, keys, lights), `services/devdb` (the lists),
`shell/today/src/image/usbhost.rs` (into the shell).

## The connector's role

`drivers/pxa-uhc/src/port.rs`. `Role` holds R4's policy and is the only
place that decides: refused unless the image allows it, at once when the
PC link is idle, "ask the user" when it is busy. Taking it writes the
device controller's `UDE` off and `UP2OCR`; giving it back restores them.
The OS gives it back before a game (the controller would write into the
shell's frozen RAM) and before the loader.

## What the emulator doesn't show

QEMU's OHCI is at the right place and drives real enumeration, but:

- its port 2 answers whatever `UP2OCR.HXS` says, and shows a true
  "connected" bit (no fixed pull-up), so presence by answer is proven by
  the driver's own model, not there;
- it reads memory coherently, so a missing cache clean passes there;
- it has no low speed over a fixed pull-up, no VBUS and no bus noise.

`cargo xtask emu-today-usb`: a hub, a keyboard, a mouse and a card reader
the OS has no use for. The mouse opens Start and a field in Tasks, the
keyboard types a task that is then read off the card image, is pulled out
with a key held, comes back, and drives Start to Back to loader.

## What the X51v must show (attended)

In this order; each one stops the ones after it.

1. **VBUS** on the connector with a host cable (multimeter, nothing plugged
   in). Until it is known, only a hub with its own power supply is used.
2. **The role switch alone**, nothing plugged in: the port's status read
   with `HXS` = 1, then back to the PC, and the loader found again.
3. A powered hub with a full-speed device, then a low-speed keyboard and a
   mouse behind it.
4. A low-speed keyboard plugged in directly (expected to fail, row 5
   above).
5. The interrupt's source number, the latency from key to screen, and the
   draw on battery with the controller running and idle.
6. A game started and left with a keyboard plugged in; a card written while
   the mouse moves.
