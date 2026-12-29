# rp-tone heard 2026-12-26: which wakes of the sound chip pop

- **Unit:** the X51v at our loader, its own speaker, 5% volume, 9:02 AM and a replay at 9:03 AM; the coordinator session's runs, the user listening. Both went home by themselves.
- **Image (sha256):** `dfef6448375b4c66...`, `rp-tone` built with `RP_TONE_WAKE=1 RP_TONE_LEVEL=5`.
- **Logs, whole:** `local/rp-tone-listen-20261226-first.txt`, `local/rp-tone-listen-20261226-replay.txt`.
- **Heard:** pops on D and E; F, G and H quiet, asked again and confirmed.

| Wake | The codec's VMID | The speaker amplifier | Up in | He heard |
|---|---|---|---|---|
| A (Dell's order and waits) | 75 ms | after it, 70 ms more | 151 ms | no pop reported |
| B | 75 ms | after it, 20 ms more | 101 ms | no pop reported |
| C | 75 ms | after it, 5 ms more | 86 ms | no pop reported |
| D | 75 ms | together with it | 81 ms | **a pop** |
| E | 40 ms | together with it | 46 ms | **a pop** |
| F | 20 ms | together with it | 26 ms | no pop reported |
| G | charged (standby) | 20 ms | 23 ms | no pop reported |
| H | charged (standby) | 5 ms | 8 ms | no pop reported |

**What it shows:** the 70 ms Dell waits after the amplifier isn't needed for a quiet wake: 5 ms did. The amplifier is not to come on together with VMID.

**What it doesn't show:** one listener, one X51v, one volume, two plays. F, quiet between two that popped, is odd and counts as unproven. Every VMID shorter than 75 ms also had the amplifier on at once, so whether 75 ms can be shorter was not asked. A's 151 ms is Dell's order in our program, not a time measured on Dell's driver (the first sound under Windows Mobile: 161 ms).

**Decided (the coordinator session):** C's order when the chip was off, H's from standby: 5 ms after the amplifier. One more listen inside kit 22 before it counts as beaten.

## The replay's lines (the first play's are the same but for the card log's number)

```
[loader: card log run-0005 in rplog/ on the SD and CF cards]
RetroPane 26 tone
wake A: VMID 75 ms, the amplifier after it and 70 ms more: up in 151 ms, the codec answered 308 us after its power (try 1), asleep true up true
wake B: VMID 75 ms, the amplifier after it and 20 ms more: up in 101 ms, the codec answered 308 us after its power (try 1), asleep true up true
wake C: VMID 75 ms, the amplifier after it and 5 ms more: up in 86 ms, the codec answered 308 us after its power (try 1), asleep true up true
wake D: VMID 75 ms, the amplifier with it and 0 ms more: up in 81 ms, the codec answered 308 us after its power (try 1), asleep true up true
wake E: VMID 40 ms, the amplifier with it and 0 ms more: up in 46 ms, the codec answered 308 us after its power (try 1), asleep true up true
wake F: VMID 20 ms, the amplifier with it and 0 ms more: up in 26 ms, the codec answered 308 us after its power (try 1), asleep true up true
wake G: from standby, the amplifier 20 ms: up in 23348 us, asleep true up true
wake H: from standby, the amplifier 5 ms: up in 8344 us, asleep true up true
RETROPANE-TONE-OK
```
