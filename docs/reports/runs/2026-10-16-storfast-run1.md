# rp-storfast run 1: the SD card by DMA, raw

- **Unit:** the X51v, the 32 GB SD card and 8 GB CF card, raw commands with no file system.
- **Log:** `local/rp-storfast-run1.txt` (the PC's copy, whole); the lines below are copied from it.
- **What it shows:** SD 7,981 KiB/s read. Raw commands: not the same test as Windows Mobile's file copy.

```
S1 read 4096 KiB commands x2 by FIFO (before): 1898 KiB/s, 0 failed
S1 read 4096 KiB commands x2 by DMA (after): 7981 KiB/s, 0 failed
S2 write 1024 KiB commands x4 by DMA (after): 4891 KiB/s, 0 failed
C2 read 4096 KiB by DMA from the window: 5887 KiB/s, 0 commands failed, 0 sectors differ from the port, 0 DMA refusals
```
