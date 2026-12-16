# X51v physical memory map

The physical windows Windows Mobile maps on the X51v. Source: the
statically mapped address table in Dell's OAL (`OEMAddressTable`: virtual base,
physical base, size in MiB), read from the A08 ROM (`DiAd_K_AximX51v_WM6_1_A08EN`,
file offset 0x17C8; identical in the copy at 0x3113C8). Block names come from
the PXA27x developer's manual memory map.

| Physical base | Size | WM virtual | Block | Confidence | Evidence |
|---|---|---|---|---|---|
| `0x00000000` | 64 MiB | `0x80000000` | CS0: boot ROM / DiskOnChip G3 | confirmed | OAL table; PXA manual |
| `0x04000000` | 64 MiB | `0x84000000` | CS1 | confirmed (mapped) | OAL table |
| `0x08000000` | 32 MiB | `0x94000000` | CS2 (static) | confirmed (mapped) | OAL table |
| `0x0C000000` | 64 MiB | `0x9C000000` | CS3: Intel 2700G (docs/hw/2700g.md) | confirmed | OAL table; 2700g.md |
| `0x10000000` | 1 MiB | `0x9B800000` | CS4: board CPLD (docs/hw/cpld.md) | confirmed | OAL table; cpld.md |
| `0x14000000` | 1 MiB | `0x9B900000` | CS5 | confirmed (mapped) | OAL table |
| `0x15000000` | 1 MiB | `0x9BA00000` | CS5 + 16 MiB | confirmed (mapped) | OAL table |
| `0x15100000` | 1 MiB | `0x9BB00000` | CS5 + 17 MiB | confirmed (mapped) | OAL table |
| `0x16000000` | 1 MiB | `0x9BC00000` | CS5 + 32 MiB | confirmed (mapped) | OAL table |
| `0x20000000` | 2 MiB | `0x96000000` | PC Card socket 0 I/O | confirmed (mapped) | OAL table; PXA manual |
| `0x28000000` | 8 MiB | `0x96200000` | PC Card socket 0 attribute | confirmed (mapped) | OAL table |
| `0x2C000000` | 4 MiB | `0x96A00000` | PC Card socket 0 memory | confirmed (mapped) | OAL table |
| `0x30000000` | 2 MiB | `0x96E00000` | PC Card socket 1 I/O | confirmed (mapped) | OAL table |
| `0x38000000` | 8 MiB | `0x97000000` | PC Card socket 1 attribute | confirmed (mapped) | OAL table |
| `0x3C000000` | 64 MiB | `0x97800000` | PC Card socket 1 memory | confirmed (mapped) | OAL table |
| `0x40000000` | 32 MiB | `0x88000000` | PXA27x peripherals | confirmed | OAL table; PXA manual |
| `0x44000000` | 1 MiB | `0x8A000000` | LCD controller | confirmed | OAL table; PXA manual |
| `0x48000000` | 1 MiB | `0x8A100000` | Memory controller | confirmed | OAL table; PXA manual |
| `0x4C000000` | 1 MiB | `0x8A200000` | USB host | confirmed | OAL table; PXA manual |
| `0x50000000` | 1 MiB | `0x8A300000` | Quick Capture (camera) | confirmed (mapped) | OAL table; PXA manual |
| `0x58000000` | 1 MiB | `0x8A400000` | Internal memory control | confirmed (mapped) | OAL table; PXA manual |
| `0x5C000000` | 1 MiB | `0x8A500000`, `0x9BD00000` | Internal SRAM (256 KiB). **RetroPane's layout** (`rp_hal_pxa27x::sram_map`, ADR-0006 amendment, checked by the build: one owner a range, none overlapping): +0 page tables 32 KiB; +32 KiB kernel 32 KiB; +64 KiB kept log copy 1, 16 KiB; +80 KiB 2700G upload staging 64 KiB (two halves); +144 KiB kernel 48 KiB; +192 KiB kept log copy 2, 16 KiB; +208 KiB kernel 48 KiB. An image that is its only user takes it whole (`diag::take_sram`), else a range at a time (`diag::take_sram_range`). RetroPane's kept log (a run log's copy for a run that may hang, `rp_hal_x51v::kept`): 16 KiB at +64 KiB and at +192 KiB; **it does not survive a watchdog reset into Dell's factory prompt** (2026-10-20: run Z's kept log was gone, both copies' headers absent, read by run K after Mail and the loader; the SDRAM run log was gone too); a soft reset untested | confirmed | OAL table; PXA manual |
| **`0xA8000000`** | **64 MiB** | `0x8C000000` | **SDRAM (SDCS2)** | **confirmed** | OAL table; HaRET boots the X50/X51 with `ramaddr 0xa8000000`, `ramsize 64M` |
| `0xAC000000` | 64 MiB | `0x90000000` | SDCS3 | likely empty on 64 MB units | OAL table maps it; HaRET's RAM size says 64 MiB in total |
| `0xE0000000` | 4 MiB | `0x8A600000` | Not a PXA27x device window | unknown | OAL table (possibly a cache-clean area) |

## Consequences for RetroPane

- **SDRAM layout used by RetroPane's bare-metal images** (until the kernel
  owns memory): `0xA8000100` HaRET's boot tags; `0xA8001320` the CPLD's
  shared shadow table (40 bytes: Windows Mobile's at hand-over, RetroPane's
  after, cpld.md "Shadow at hand-over"); `0xA8004000` bring-up page
  table (16 KiB); **`0xA8008000`–`0xA8400000` the image area** (4,064
  KiB: each image's code, data, zeroed RAM and stacks; R208, built
  2026-12-01, below); **`0xA8400000`–`0xA8500000`
  the resident loader** (ADR-0012); `0xA8500000` the run log (64 KiB); `0xA8510000` the trace ring (4 KiB, item 54); `0xA8511000` the card log's state and sector buffer (4 KiB), `0xA8512000` the board record (4 KiB: what the loader found at its first start and puts back after every image, quality audit C39) and `0xA8520000` what a run logs past the run log, for its card log (192 KiB; `rp_hal_x51v::cardsink`, docs/hw/sd.md); the top MiB (`0xFFF00000`) maps this MiB (`mmu::HIGH_PHYS`), whose fixed pages are `0xA85F0000` the vector page, `0xA85F1000` the KData page and `0xA85F2000` the top MiB's second-level table (1 KiB), once an image splits that MiB into pages (ADR-0010 rule 8), and `0xA85F8000` the cache-clean area (32 KiB);
  `0xA8800000` scratch (4 MiB, up to `0xA8C00000`; a bare-metal image's only);
  **in the OS `0xA8600000` to the top (58 MiB) is the kernel's instead**
  (`rp_hal_x51v::devices::take_os_ram`, 2026-12-04): the shell's pool from
  its start, the picture store first (8.6 MB), the scratch region's addresses
  inside it. This list didn't say so, and from 2026-12-10 to 2026-12-16 the
  OS's Bluetooth and Wi-Fi took the scratch while the pictures were in it
  (R820); the two hand-outs refuse each other now;
  `0xA9000000` the kernel's RAM pool (48 MiB); **the port runner's pool from
  `0xA8C00000` instead** (52 MiB to the top: the RAM pool and the 4 MiB
  below it that sat unused; `rp_hal_x51v::devices::take_port_pool`, the
  same one-owner flag; R298, 2026-11-16: Half-Life's heap had run out at
  35 of 64 MiB).
- **SDRAM starts at 0xA8000000, not at the PXA27x's bank 0 (0xA0000000).**
  Nothing is at 0xA0000000 on this board. Bare-metal images load at
  `0xA8008000`, the address HaRET copies a kernel to (`ramaddr` + 32 KiB), with
  its boot tags at `0xA8000100`. **Measured on a real X51v (2026-10-11):**
  HaRET's machine detection doesn't apply its X50/X51 entry to this device;
  it falls back to `ramaddr 0xA0000000` and copies the kernel into empty
  address space (its read-back there hangs the bus). The SD kit's
  `default.txt` therefore sets `ramaddr 0xa8000000` explicitly. The same run
  confirmed the visible framebuffer at physical `0x0C000000` (2700G memory). The emulator places its RAM to match
  (retropane-qemu `hw/arm/x51v.c`, rp-v0.6.0 and later).

## The image area to 4 MiB (R208: planned 2026-11-30, built 2026-12-01)

Rule 0. The 928 KiB image area is a layout choice, not the hardware's.
HaRET's convention loads at `0xA8008000`, and the bring-up map points the
top MiB (`0xFFF00000`, home of the high vectors) at SDRAM's first MiB, so
the vector page falls at `0xA80F0000` (+`0xF0000`) and caps every image
below it. The 3 MiB above (`0xA8100000`-`0xA8400000`) holds only the
zeroed RAM of the two images that outgrew the area (rp-today, the port
runner with its 2 MiB stack), and `0xA8550000`-`0xA8800000` (about 2.7 MiB
between the card log and scratch) is idle.

**The plan:** point the top MiB's section at `0xA8500000`. The fixed pages
keep their order and offsets inside it: the vector page at `0xA85F0000`,
KData at `0xA85F1000`, the second-level table at `0xA85F2000`, the
whole-D-cache clean area at `0xA85F8000` (32 KiB), all in today's idle
gap. The image area becomes `0xA8008000`-`0xA8400000` (4,064 KiB, 4.4
times today's) for each image's code, data, zeroed RAM and stack, so
`--defsym=__ram_at` goes away (rp-today and the port runner link as every
other image does). The resident loader (`0xA8400000`), the logs, scratch
and the pools don't move.

**What changes:** `rp_hal_pxa27x::mmu` (`VECTORS_PHYS`, `KDATA_PHYS`,
`HIGH_L2`, the bring-up section), `cpu::CLEAN_REGION`, `boot/link.x`,
`rp_hal_x51v::devices::IMAGE_MAX`, xtask's size checks (`FREE_RAM`, the
image area), the two build scripts' `__ram_at`, the kernel's own map tests,
and the loader (it loads into the area and must refuse past its new end).
ADR-0010 rule 8's pages are unchanged in what they are, only where.

**Built 2026-12-01** as planned (`mmu::HIGH_PHYS`; `boot/link.x`'s
region now ends at the loader, so the linker itself refuses an image
past it; `__ram_at` and `FREE_RAM` gone). **Both ways compatible with the
loader on the cards:** the loader starts again from its own `_start`
every time an image returns, rebuilding its vectors and page table, so
an image of the new layout runs under the old loader (as long as its loaded bytes fit
the old loader's 928 KiB limit) and the old images run under the new
one. The larger area is usable on the X51v once the next kit reinstalls
the loader.

**Proof:** every image booted in the emulator (the full suite, its times in
`target/emulator/suite-times.txt`), `cargo xtask stacks`, the size checks;
then the loader's reinstall on both cards at the next kit, the owner's ready
first, with Today, an app and Half-Life started from it.

## Open questions

- Is anything at `0xAC000000` (SDCS3)? A probe on real hardware will tell
  (128 MB units have been reported but not confirmed).
- What is the 4 MiB window at `0xE0000000`?
