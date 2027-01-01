# The OS's own sleep (R740, R372, R659; ADR-0031)

**Status, 2026-12-26: pieces written, not joined. No sleep of ours has run,
neither in the emulator nor on the X51v.** Nothing sleeps the X51v without the
ready by name.

**The lighter rest, standby, has its own plan:** [standby-os.md](standby-os.md).

**The code is on the branch `claude/battery-sleep`, out of kit 22** (Claude's
call): `hal/pxa27x/src/sleep.rs`, the run `images/power/src/asleep.rs` and
its emulator check. Four values in it are Dell's with nothing yet to beat
them or prove them right for the board, and rule 0's guard takes no such
value unproven. Each comes back with the proof beside it:

| Value | Dell's | What proves or replaces it |
|---|---|---|
| `ASLEEP_AT`, the clock it goes in from | 91 MHz | a choice, not the hardware: to try: from 208 MHz at that clock's own voltage; mA asleep and the wake's time, both ways |
| `PINS_ASLEEP`, each pin's state asleep | twelve words | mA asleep, pin group by pin group against ours |
| `PCFR_ASLEEP` | `0x5031` | bit 5 has no name in Linux's list; Intel's Developer's Manual (280000) was read online on 2026-12-25 for its reset sections only, its pages on this register not yet: read those first, then a run with and without the bit |
| `PSLR_ASLEEP`, the wake's wait for the power | `0xCC400004` | the board's supplies set the shortest; only a run on the X51v shows it |

The fifth, the memory's refresh, is worked out by our own rule since 2026-12-26.

## The nine jobs (docs/design/device-rule0.md on the drivers' branch)

| Job | What | With |
|---|---|---|
| 1.5 | suspend: memory kept, the rest off | the first sleep in the OS |
| 1.10 | coming back | the same |
| 1.9, 4.5 | what wakes it; a key, and which one is told | the same |
| 22.2 | an alarm wakes it | the same |
| 1.7 | wait for a card or radio that is settling | the same |
| 2.4 | charging safely while asleep | after it, same code |
| 1.11 | fully power off | after it, same code |
| 14.7 | the flash chip's deep power-down | alone, below |

## Going down, in order

| Step | Uses | State |
|---|---|---|
| 1. ask | `rp_kernel_power::rest`, `Shell::next_wake` | written |
| 2. the face and light off, the 2700G stopped | `memsleep`, the light's driver | parts written |
| 3. radios, sound, card let go; no DMA running | `hosts::moving`, `cardsink::settle_sd` | to write |
| 4. record, door, alarm, `PWRMODE` 3 | `rp_hal_pxa27x::sleep::enter` | written |

## Coming back, in order

| Step | Uses | State |
|---|---|---|
| 1. registers and memory maps from the record | `sleep.rs` | written |
| 2. voltage, then the OS's clock | `clocks`, ADR-0031 D6 | to join; writes the voltage pins |
| 3. why it woke: button, key, alarm, dock, cable | `PEDR`, `PKSR` | to write; Dell ignores a second press for 2 s |
| 4. the card, and both slots taken as changed | `cardback.rs` (R1168) | on the drivers' branch |
| 5. the screen | `rebuild::run`, then the picture drawn again | ran on the X51v only from a chip with power |
| 6. sound and radios, when next used | their own starts | to join |
| 7. an alarm: rings and shows as today | `wake_for_alert` | written |

**Unused and nobody pressed anything** (the hourly look, the pack's heat while
charging): steps 5 and 6 are skipped and it sleeps again.

## The first visit

Both watched built with `RP_OWNER_PRESENT` (ADR-0012): a freeze stays dark
until the user presses reset.

- **First, standby: `rp-power` with `RP_POWER_STANDBY`.** Does the clock's
  alarm wake this board, with no bootloader and no clock change? Its last line
  must count 4 in standby: 0 means the chip only idled, and nothing was
  shown (so in the emulator, which has no standby). A only if it woke by itself.
  It lowers the voltage first (ADR-0031, "The way into standby"), so it needs his
  yes for that by name; its first trip goes without the standby and must PASS.
- **A. `rp-power` with `RP_POWER_SLEEP`,** about a minute and the load. Two
  sleeps; the user presses power once. It answers whether the bootloader
  comes back to us. If it doesn't, Windows Mobile starts or the reset button
  is needed, and the visit ends.
- **B. The OS,** only after A: sleep and wake by power, wake by a key, an alarm
  two minutes ahead. About 10 minutes (an estimate).

## The flash chip (14.7)

Dell's driver sends the chip to deep power-down itself when idle (the drivers'
branch, docs/hw/flash.md), so it may already be asleep at our start. **There is
no plain read of it:** each register read needs a write first (`0x101A`, which
register is meant), and a chip in deep power-down may be woken by it. So the
look is not part of visit A; it waits for approval, like the sleep command.
