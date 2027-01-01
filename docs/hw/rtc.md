# The real-time clock (PXA270 RTC)

**Why it matters:** the OS started from the card (docs/design/os-build.md
O2) has no PC to tell it the time. The PXA270's real-time clock keeps
counting while Windows Mobile runs, sleeps and soft-resets, so the OS can
carry the PC's last time forward by it.

| Fact | Value | Confidence | Source |
|---|---|---|---|
| The counter, `RCNR` | `0x4090_0000`, 32 bits, counts up once per RTC tick | likely | Intel PXA27x Developer's Manual, "Real-Time Clock" (register summary) |
| The tick's trim, `RTTR` | `0x4090_000C`; its divider makes the tick 1 Hz from the 32.768 kHz crystal when set as the manual says (Windows Mobile's OAL sets it) | likely | the same chapter |
| `RTTR` as found | `0x80007FFF`: the plain divide by 32,768, no trim; bit 31, its lock, set, so the trim stays until a reset clears it | measured (2026-12-26, X51v, twice) | `docs/reports/runs/2026-12-26-drivers-visit-1.md` (`rp-film`); `rp-asfound` the same day |
| Who sets it | Dell's start code, on a cold start: `0x8000_7FFF`, a constant, the same for every unit. Unless a mark in RAM says the time is good, it also puts `RCNR` back to 0 | D (code), high | `nk.exe` (a08) `0x8C201000`, `0x8C201080` |
| An alarm (`RTAR`) written 3 s ahead and microseconds before a standby | the chip stood by for up to 34 s; `RTSR` AL read 0 after | seen once (2026-12-28, X51v). **Two readings are open:** it never matched (a guess: not yet on the 32 kHz side when the rest stopped), or it matched, did not wake the chip, and the reset button pressed in that time cleared AL, `PEDR` and the timer. `RTSR`'s ALE and `RCSR` right after the next one tell them apart | `docs/reports/runs/2026-12-28-standby-1.md` |
| An alarm written at least a second before a standby, 3, 5 and 20 s ahead (`rtc::Alarm::set_ahead`) | ended each of four standbys on its second; AL and ALE set after | measured (2026-12-28, X51v) | `docs/reports/runs/2026-12-28-standby-2.md` |
| Dell's kernel before its sleep | the alarm at least 10 s ahead, else up to an hour | confirmed (code, `0x8c24c604`) | A08's kernel |
| What Windows Mobile keeps in `RCNR` | seconds since 1950-01-01 of its own clock (whether UTC or local is not known: seen only at its default date) | likely | X51v, 2026-12-25: its test program wrote `2005-07-01 00:04:02` at about 22:00, and `RCNR` read back from kit 20's start (1751336116 at 00:11:06) puts 2005-07-01 00:00:00 at 21:55:50 with that epoch |
| A start of Windows Mobile that has lost its date puts `RCNR` at 2005-07-01 00:00:00 | three times in one week: 2026-12-23 09:18, 12-25 01:01, 12-25 21:55:50 | likely (which kind of restart does it is not known) | the X51v's logs today-0239 to kit20-rp-today-0002 |
| The tick is 1 Hz on the X51v, and it keeps counting from one RetroPane start to the next through the loader | 15.7 h and 36.6 h within about a minute | likely | the same logs against the PC's time; the count between a restart of Windows Mobile and the loader's start goes on too |

**The crystal's error is nobody's (R1310, 2026-12-26).** Dell divides by the same number on every unit
and locks it; ours adds the counted seconds as they are. A 32.768 kHz crystal is commonly 20 parts in a
million off, up to about 50 s a month; this X51v's is not measured. Ours can learn it: each time the dock
gives the PC's time we have a true time beside a count, and two of them days apart give this unit's own error,
to be taken off as the seconds are added. In software, so the lock doesn't matter.
**Built 2026-12-27 (`clock::Rate`), not yet run on the X51v:** two stretches of two days or more must agree within
24 parts in a million before it is believed, so a counter Windows Mobile set in between teaches it nothing; the
figure gets finer the longer the counter runs on. The running clock, which counts another crystal, is held to it.
The log's `clock: count` line names the error once it is known.

**How RetroPane uses it (`rp_hal_pxa27x::rtc`, `rp_today::clock::Anchor`):**
whenever a PC load gives the time (`RPTIM`), the shell keeps that time
with the `RCNR` reading beside it on the card (`RPCLK`). Started later
from the card, it adds the seconds `RCNR` has counted since to the kept
time. A count that went backwards or more than about a year forward (the
clock reset or a different card) is not trusted. **Not yet as meant
(R1216):** if the card also holds an older time file than the kept time,
the shell takes that file as a new PC time and shows it.

## How long it has been on (`uptime.dll`, R740)

> **Source:** (D) the A08 ROM's `uptime.dll`, read in full 2026-12-25. D
> (code), high. It shows nothing itself: programs could ask it.

- Kept in the registry, in seconds, whole and since the last stop: time awake,
  time in use, time by the clock (asleep counted), and the device's life.
- Written every 600 s and at each sleep or stop, so a crash loses up to ten
  minutes of the count.
- Why it last stopped, and when, with a count of each: a normal stop, a reset, an empty
  battery, a crash (no stop was written), and a "user fix": a start less than
  180 s after a normal stop, taken for someone restarting to cure something.

**Ours (`shell/today/src/ontime.rs`, in the OS from 2026-12-26):** the same figures and reasons, told to the run log
at each start. No timer of its own: the count is one record in the settings' sector, written with any save of
theirs, as the screen goes off, on an empty battery, once an hour, and as the system leaves, so a cut loses an hour
at most and the first save after a start takes the old reason away. Where the user sees it is a question of looks,
so the user's.
