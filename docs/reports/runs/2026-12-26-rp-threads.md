# rp-threads, 2026-12-26: thread switches, sleeps and an interrupt's wake on the X51v

- **Unit:** the X51v at our loader, in the dock, 1:25 AM; the coordinator session's run. The image is built at `6a8fb7055`, sha256 `6ff2995a14e6cc05...`.
- **Log, whole:** `local/rp-threads-20261226.txt`; its lines are below.
- **The figures:** the log counts the 3.25 MHz timer. 23,601 ticks over 2,000 switches are 3,631 ns a switch (October: 12.2 us). The latest of five 10 ms sleeps was 35 ticks late, 10.8 us (October: 17). The slowest of three timer interrupts took 32 ticks, 9.8 us, to reach the thread waiting on it (October: 8).
- **Not a win over Windows Mobile.** These threads run in the kernel, with no system call in or out and nothing else on the processor. Windows Mobile's 6,117 ns a switch and 1,921 us, the worst of 20 sleeps (`2026-10-23-wm-baseline-stock.md`) were taken by an ordinary program among every other thread of the system. The records said the same and now say what differs.
- **What would settle it:** the same ping-pong and the same 20 sleeps as an ordinary program on the whole OS.
- **An interrupt's way to its thread has no figure of Windows Mobile's at all.** One would take a small driver loaded there that times a timer's match to its waiting thread; `rp-wmbench` and `rp-wmdrivers` have no such test.

```
[loader: image intact after the cache flush]
[loader: card log threads-0001 in rplog/ on the SD and CF cards]

RetroPane 26 threads test
BENCH thread_switch 23601 2000
BENCH sleep_lateness_max 35 1
THREADS ping-pong OK
THREADS interrupt thread OK
BENCH irq_to_thread_max 32 1
THREADS mutex inheritance OK
THREADS sleep OK
USER mode OK
USER yield OK
USER preempted OK
USER preempted after a system call OK
USER fault contained OK
USER iWMMXt lazy switch OK
USER KData OK
THREADS kernel preempted OK
THREADS FCSE native slot OK
RETROPANE-THREADS-OK
stack: deepest 472 of 16384 bytes
[card log closed: the run returned; 9 sector writes before this line, 0 refused, slowest 10726 us, 0 bytes dropped]
```
