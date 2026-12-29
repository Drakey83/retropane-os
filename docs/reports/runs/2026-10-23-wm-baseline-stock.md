# rp-wmbench under Windows Mobile, 2026-10-23: Dell's own drivers at the stock clock

- **Unit:** the X51v, Windows Mobile 6.1 (build 20273), `rp-wmbench` run by hand, alone after a reset to Dell's default clock (the device's own clock said 2005-07-02).
- **Log:** `local/rp-wm-baseline-stock.txt` (the PC's copy, whole); the lines below are copied from it.
- **What it shows:** Windows Mobile's file reads from the SD card came to 4,805-5,068 KB/s here, where storage-speed.md B6 compares against 2,987 from an earlier run: that "1.7x" was against the slower of two runs. Its writes run from 372 to 1,911.

```
BENCH cpu_mhz_estimate 626 MHz
BENCH thread_switch 6117 ns
BENCH sleep_lateness_max 1921 us
BENCH gdi_fill_screen 2982261 ns
BENCH gdi_bitblt_screen 4527461 ns
BENCH card_here_write_4m 1911 KB/s
INFO card_here_write_4m_again 1449 KB/s
BENCH card_here_read_4m 5068 KB/s
BENCH SD_Card_write_4m 724 KB/s
INFO SD_Card_write_4m_again 372 KB/s
BENCH SD_Card_read_4m 4805 KB/s
BENCH CF_Card_write_4m 195 KB/s
INFO CF_Card_write_4m_again 237 KB/s
BENCH CF_Card_read_4m 1928 KB/s
```
