# 0x85C bit 7 on and off: rp-tabench run 7, 2026-10-26

- **Unit:** the X51v, `rp-tabench` run 7, unattended.
- **Log:** `local/rp-tabench-run7.txt` (the PC's copy, whole); the lines below are copied from it (1,000 quads of 16 pixels, five frames each way).
- **What it shows:** with the bit off for a scene's body, the render takes the same 22.57 ms and every word of the picture is the same. The bit has no other value to try, so nothing beats it. The processor's 6% less here is the first frame's; the five frames' ranges meet (9,605-9,885 us against 9,607-10,211).

```
TA, DELL'S FEED: TA done 5; CPU 10211 us first, 9607-10211 us all (free during DMA 0 us); TA 10850 us; render 22568 us first, 22556-22572 us; 38028 words (152112 bytes); FIFO deepest 510 words, 994 status reads; frames 2-5 as the first: 4 of 4; first frame's words unlike the binner's: 0
TA, DELL, 85C BIT 7 OFF: TA done 5; CPU 9606 us first, 9605-9885 us all (free during DMA 0 us); TA 10247 us; render 22568 us first, 22568-22576 us; 38028 words (152112 bytes); FIFO deepest 510 words, 518 status reads; frames 2-5 as the first: 4 of 4; first frame's words unlike the binner's: 0
```
