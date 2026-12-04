# The real-time clock (PXA270 RTC)

**Why it matters:** the OS started from the card (docs/design/os-build.md
O2) has no PC to tell it the time. The PXA270's real-time clock keeps
counting while Windows Mobile runs, sleeps and soft-resets, so the OS can
carry the PC's last time forward by it.

| Fact | Value | Confidence | Source |
|---|---|---|---|
| The counter, `RCNR` | `0x4090_0000`, 32 bits, counts up once per RTC tick | likely | Intel PXA27x Developer's Manual, "Real-Time Clock" (register summary) |
| The tick's trim, `RTTR` | `0x4090_000C`; its divider makes the tick 1 Hz from the 32.768 kHz crystal when set as the manual says (Windows Mobile's OAL sets it) | likely | the same chapter |
| What Windows Mobile keeps in `RCNR` (seconds from which epoch, UTC or local) | not known, and not needed: RetroPane uses only the difference between two readings | unknown | — |
| The tick is 1 Hz on the X51v, and it keeps counting through a soft reset and HaRET | to check | guess | the OS kit's first step reads it against the PC's time (verify-yourself rule) |

**How RetroPane uses it (`rp_hal_pxa27x::rtc`, `rp_today::clock::Anchor`):**
whenever a PC load gives the time (`RPTIM`), the shell keeps that time
with the `RCNR` reading beside it on the card (`RPCLK`). Started later
from the card, it adds the seconds `RCNR` has counted since to the kept
time. A count that went backwards or more than about a year forward (the
clock reset or a different card) is not trusted: the shell then says it
has no current time rather than showing a wrong one.
