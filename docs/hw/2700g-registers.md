# The 2700G's system registers: Intel's datasheet against the X51v

**What this is (R84, 2026-12-02):** every register Intel's datasheet lists
below the MBX block (section 4.2's map, `0x03FE_0000`-`0x03FE_2340`, offsets
here from `0x03FE_0000`), its reset value and access as the datasheet gives
them, and what the X51v reads under Windows Mobile (run S,
`rebuild::HEALTHY`). Source: "Intel 2700G Multimedia Accelerator
Datasheet" (`local/datasheets/intel-2700g.pdf`, text `intel-2700g.txt`),
read by a script and checked by hand where the text broke. **The datasheet
is a claim until the X51v shows it** (the verify-yourself rule): the
reset column is Intel's word for its revision; the run S column is
measured. A bold run S value differs from Intel's reset (Windows Mobile or
Dell set it, or the chip differs).

**Held by a test:** `rp-drv-mbx-display`'s
`our_register_maps_match_intels_datasheet` reads this table and fails if
`SNAPSHOT_REGS`, `SAVED_REGS` or `HEALTHY` names a register at an offset
this table doesn't, so a typo in a map can't hide.

## What the check found

- **Names and offsets: our map is Intel's.** Of `SNAPSHOT_REGS`'s 146
  registers (Linux mbxfb's names), 144 match Intel's name and offset
  exactly. The four Intel registers we don't read are the write-only resets
  and clear (`SYSRST`, `SINTCLR`, `PWMRST`, `LMRST`), left out on purpose.
  `SAVED_REGS`' `LCDCONFIG` is Intel's `LCD_CONFIG`.
- **Fields: every one our display driver uses is Intel's.** All 31
  `Field`s in `rp-drv-mbx-display` (the planes' control, stream, base,
  stride and position words, the scaler's order and pitches, the cursor and
  video clock enables, the timing registers' 12-bit pairs) sit at the bits
  Intel's tables give, checked by a script over the datasheet's bit tables
  (2026-12-02). Intel's sheet has nothing on the MBX core, the 2D engine or
  the video decoder (`0x4000` and up): those stay facts from Dell's code
  and our runs.
- **Two clocks Intel doesn't document: `M24CLK` (`0x50`) and `MBXCLK`
  (`0x54`).** The datasheet's clock list goes from `MEMCLK` (`0x4C`) to
  `SDCLK` (`0x58`). Both come from mbxfb and are proven on the X51v
  (`MBXCLK`'s divide is ADR-0035's lever, divide 1 the 2.17x result), so
  the 3D and video cores' clocks are ours from measurement, not Intel's.
- **The chip is a later revision than the sheet:** `ID` reads `0x01727189`
  on the X51v, Intel's reset `0x00727189`. Every datasheet fact is for
  revision 0 until a run shows it on ours (the RGB scaler's undocumented
  path, run D, may be one such difference).
- **Intel's reset memory timing is tighter than Dell's** (`LMTIM`
  `0x52272`: tRAS 5, tRP 2, tRCD 2, tRC 7, tDPL 2; `LMTYPE` `0xEC9`: CL3,
  4 banks, 12 rows, 9 columns; `LMREFRESH` 1552 clocks) against Dell's
  `0x73392` (tRAS 7, tRP 3, tRCD 3, tRC 9) with CL2 and 8 columns at
  99.67 MHz. Intel's reset values are for a generic part at the reset
  clock, so they're a lead for inherited-values A9 (the refresh period and
  timing stepped at each clock), not a setting. Intel's rule tRP + tRAS >=
  tRC (4.11.7) now holds every timing `Speed::rated` makes, in a test
  (`every_rated_timing_keeps_intels_rule_and_fits_its_fields`, each field
  in its 4 bits up to 176 MHz).
- **Display fetch: Windows Mobile changed `DMCTRL`** from Intel's
  `0x18383808` (thresholds UV 24, Y 56, graphics 56, burst 8 words) to
  `0x10303010` (UV 16, Y 48, graphics 48, burst 16). Bits 31:30
  (`MEM_REF`) can hold the memory's refresh off the active picture
  (horizontal or vertical blanking only); both leave it 0 (any time). The
  thresholds, burst and refresh window are a lead for C70 (the video
  plane's under-run) and for the display's share of memory under 3D load:
  measured, never copied.
- **Colour conversion: Windows Mobile's `CSC02`-`CSC04` differ from
  Intel's SDTV defaults** (`0x95199`, `0x39879C`, `0x10292A` against
  `0x951CB`, `0x3BBFC9`, `0x10E92A`): the video plane's YUV-to-RGB matrix
  is Dell's choice, not the reset; ours is computed when the video decoder
  is built (BT.601 or BT.709 by the stream).
- **Gamma: Intel's reset ramp is linear** (`0x101010` a step); Windows
  Mobile's graphics ramp ends at `0xFDFDFD` (the `WM_GAMMA` reference the
  screen's own calibration replaced).
- **The datasheet's own slips** (read as typos, the meaning plain):
  `VIDGAM16`'s row is printed `GFXGAM16`; index 12's default is printed
  `0x0C0C0C0` in both gamma tables; `LMREFRESH`'s field is printed as bits
  1:0 though its default (1552) needs 11; `MINTSTAT` is titled "Mater".

## The table

| Offset | Symbol | Intel's reset | The X51v under WM (run S) | Access | Section |
|---|---|---|---|---|---|
| `0x0000` | SYSCFG | `0x00000000` | `0x00000000` | R/W, RO | 4.3.1 |
| `0x0004` | PFBASE | `0x00000000` | `0x00000000` | R/W | 4.3.2 |
| `0x0008` | PFCEIL | `0x03FDFFE0` | `0x03FDFFE0` | R/W | 4.3.3 |
| `0x000C` | POLLFLAG | `0x00000000` | `0x00000000` | R/W | 4.3.4 |
| `0x0010` | SYSRST | `0x00000000` | not read (a write-only reset or clear) | R/W | 4.3.5 |
| `0x0014` | NINTPW | `0x00000096` | **`0x0000001C`** | R/W | 4.4.1 |
| `0x0018` | MINTENABLE | `0x00000000` | **`0x0000800F`** | R/W | 4.4.2 |
| `0x001C` | MINTSTAT | `0x00000000` | `0x00000000` | RO | 4.4.3 |
| `0x0020` | SINTENABLE | `0x00000000` | `0x00000000` | R/W | 4.4.4 |
| `0x0024` | SINTSTAT | `0x00000000` | **`0x00000010`** | R/W | 4.4.5 |
| `0x0028` | SINTCLR | `0x00000000` | not read (a write-only reset or clear) | R/W | 4.4.6 |
| `0x002C` | SYSCLKSRC | `0x00000000` | **`0x00000002`** | R/W | 4.5.1 |
| `0x0030` | PIXCLKSRC | `0x00000000` | **`0x00000001`** | R/W | 4.5.2 |
| `0x0034` | CLKSLEEP | `0x00000000` | `0x00000000` | R/W | 4.5.3 |
| `0x0038` | COREPLL | `0x00000FC4` | **`0x00000BB1`** | R/W | 4.5.4 |
| `0x003C` | DISPPLL | `0x00000FC4` | **`0x00000FC5`** | R/W | 4.5.5 |
| `0x0040` | PLLSTAT | `0x00000000` | **`0x00000007`** | R/W, RO | 4.5.6 |
| `0x0044` | VOVRCLK | `0x00000000` | `0x00000000` | R/W | 4.5.7 |
| `0x0048` | PIXCLK | `0x00000000` | **`0x00000001`** | R/W | 4.5.8 |
| `0x004C` | MEMCLK | `0x00000000` | **`0x00000001`** | R/W | 4.5.9 |
| `0x0050` | M24CLK | none given | `0x00000002` | R/W | not in Intel's sheet (Linux mbxfb) |
| `0x0054` | MBXCLK | none given | `0x00000005` | R/W | not in Intel's sheet (Linux mbxfb) |
| `0x0058` | SDCLK | `0x00000000` | **`0x00000001`** | R/W | 4.5.10 |
| `0x005C` | PIXCLKDIV | `0x00000001` | `0x00000001` | R/W | 4.5.11 |
| `0x0060` | LCD_CONFIG | `0x00000001` | **`0x2EFA0000`** | R/W | 4.6.1 |
| `0x0064` | ODFBPWR | `0x00000007` | **`0x00000000`** | R/W | 4.7.1 |
| `0x0068` | ODFBSTAT | `0x00000001` | **`0x00000004`** | RO | 4.7.2 |
| `0x006C` | GPIOCGF | `0x00000000` | **`0x00000001`** | R/W | 4.8.1 |
| `0x0070` | GPIOHI | `0x00000000` | `0x00000000` | WO | 4.8.2 |
| `0x0074` | GPIOLO | `0x00000000` | `0x00000000` | WO | 4.8.3 |
| `0x0078` | GPIOSTAT | `0x00000000` | `0x00000000` | RO | 4.8.4 |
| `0x0200` | PWMRST | `0x00000000` | not read (a write-only reset or clear) | R/W | 4.9.1 |
| `0x0204` | PWMCFG | `0x00000000` | **`0x00000003`** | R/W | 4.9.2 |
| `0x0210` | PWM0DIV | `0x00000000` | `0x00000000` | R/W | 4.9.3 |
| `0x0214` | PWM0DUTY | `0x00000000` | `0x00000000` | R/W | 4.9.4 |
| `0x0218` | PWM0PER | `0x00000004` | `0x00000004` | R/W | 4.9.5 |
| `0x0220` | PWM1DIV | `0x00000000` | `0x00000000` | R/W | 4.9.6 |
| `0x0224` | PWM1DUTY | `0x00000000` | `0x00000000` | R/W | 4.9.7 |
| `0x0228` | PWM1PER | `0x00000004` | `0x00000004` | R/W | 4.9.8 |
| `0x0FF0` | ID | `0x00727189` | **`0x01727189`** | RO | 4.10.1 |
| `0x1000` | LMRST | `0x00000000` | not read (a write-only reset or clear) | R/W | 4.11.1 |
| `0x1004` | LMCFG | `0x00000000` | **`0x00000027`** | R/W | 4.11.2 |
| `0x1008` | LMPWR | `0x00000000` | `0x00000000` | R/W | 4.11.3 |
| `0x100C` | LMPWRSTAT | `0x00000000` | `0x00000000` | RO | 4.11.4 |
| `0x1010` | LMCEMR | `0x00000000` | `0x00000000` | R/W | 4.11.5 |
| `0x1014` | LMTYPE | `0x00000EC9` | **`0x00000AC8`** | R/W | 4.11.6 |
| `0x1018` | LMTIM | `0x00052272` | **`0x00073392`** | R/W | 4.11.7 |
| `0x101C` | LMREFRESH | `0x00000610` | **`0x00000615`** | R/W | 4.11.8 |
| `0x1020` | LMPROTMIN | `0x00000000` | `0x00000000` | R/W | 4.11.9 |
| `0x1024` | LMPROTMAX | `0x03FDFFFF` | **`0x03FDFFFC`** | R/W | 4.11.10 |
| `0x1028` | LMPROTCFG | `0x00000000` | `0x00000000` | R/W | 4.11.11 |
| `0x102C` | LMPROTERR | `0x00000000` | `0x00000000` | RO | 4.11.12 |
| `0x2000` | GSCTRL | `0x00000000` | **`0x3C0EFA7F`** | R/W | 4.12.1.1 |
| `0x2004` | VSCTRL | `0x00000000` | **`0x0600780F`** | R/W | 4.12.2.1 |
| `0x2020` | GBBASE | `0x00000000` | `0x00000000` | R/W | 4.12.1.2 |
| `0x2024` | VBBASE | `0x00000000` | `0x00000000` | R/W | 4.12.2.2 |
| `0x2040` | GDRCTRL | `0x00000000` | **`0x00FFFFFF`** | R/W | 4.12.1.3 |
| `0x2044` | VCMSK | `0x00000000` | **`0x00FFFFFF`** | R/W | 4.12.2.3 |
| `0x2060` | GSCADR | `0x00000000` | **`0x80000000`** | R/W | 4.12.1.4 |
| `0x2064` | VSCADR | `0x01000000` | `0x01000000` | R/W | 4.12.2.4 |
| `0x2084` | VUBASE | `0x00000000` | `0x00000000` | R/W | 4.12.2.5 |
| `0x20A4` | VVBASE | `0x00000000` | `0x00000000` | R/W | 4.12.2.6 |
| `0x20C0` | GSADR | `0x00000000` | **`0x0EC00000`** | R/W | 4.12.1.5 |
| `0x20C4` | VSADR | `0x00000000` | `0x00000000` | R/W | 4.12.2.7 |
| `0x2100` | HCCTRL | `0x00000000` | `0x00000000` | R/W | 4.12.4.1 |
| `0x2110` | HCSIZE | `0x00000000` | **`0x40000000`** | R/W | 4.12.4.2 |
| `0x2120` | HCPOS | `0x00000000` | `0x00000000` | R/W | 4.12.4.3 |
| `0x2130` | HCBADR | `0x00000000` | `0x00000000` | R/W | 4.12.4.4 |
| `0x2140` | HCCKMSK | `0x00000000` | **`0x00FFFFFF`** | R/W | 4.12.4.5 |
| `0x2150` | GPLUT | `0x00000000` | `0x00000000` | R/W | 4.12.1.6 |
| `0x2154` | DSCTRL | `0x00000000` | **`0x8000002A`** | R/W | 4.13.1 |
| `0x2158` | DHT01 | `0x00000000` | **`0x00400288`** | R/W | 4.13.3 |
| `0x215C` | DHT02 | `0x00000000` | **`0x00500050`** | R/W | 4.13.4 |
| `0x2160` | DHT03 | `0x00000000` | **`0x02300230`** | R/W | 4.13.5 |
| `0x2164` | DVT01 | `0x00000000` | **`0x00020284`** | R/W | 4.13.6 |
| `0x2168` | DVT02 | `0x00000000` | **`0x00030003`** | R/W | 4.13.7 |
| `0x216C` | DVT03 | `0x00000000` | **`0x02830283`** | R/W | 4.13.8 |
| `0x2170` | DBCOL | `0x00000000` | `0x00000000` | R/W | 4.13.13 |
| `0x2174` | BGCOLOR | `0x00000000` | `0x00000000` | R/W | 4.12.3.1 |
| `0x2178` | DINTRS | `0x00000000` | **`0x00000005`** | R/W | 4.13.17 |
| `0x217C` | DINTRE | `0x00000000` | `0x00000000` | R/W | 4.13.18 |
| `0x2180` | DINTRCNT | `0x00000000` | `0x00000000` | R/W | 4.13.19 |
| `0x2184` | DSIG | `0x00000000` | **`0x0FE6D32F`** | RO | 4.13.14 |
| `0x2188` | DMCTRL | `0x18383808` | **`0x10303010`** | R/W | 4.13.16 |
| `0x218C` | CLIPCTRL | `0x00000000` | `0x00000000` | R/W | 4.14.1 |
| `0x2190` | SPOCTRL | `0x00000000` | **`0xC8030000`** | R/W | 4.14.2 |
| `0x2194` | SVCTRL | `0x00000000` | `0x00000000` | R/W | 4.14.3 |
| `0x2198` | VSCOEFF0 | `0x00000000` | `0x00000000` | R/W | 4.14.5 |
| `0x219C` | VSCOEFF1 | `0x00000000` | `0x00000000` | R/W | 4.14.5 |
| `0x21A0` | VSCOEFF2 | `0x00000000` | `0x00000000` | R/W | 4.14.5 |
| `0x21A4` | VSCOEFF3 | `0x00000000` | `0x00000000` | R/W | 4.14.5 |
| `0x21A8` | VSCOEFF4 | `0x00000000` | `0x00000000` | R/W | 4.14.5 |
| `0x21B0` | SHCTRL | `0x00000000` | **`0x20000000`** | R/W | 4.14.4 |
| `0x21B4` | HSCOEFF0 | `0x00000000` | `0x00000000` | R/W | 4.14.7 |
| `0x21B8` | HSCOEFF1 | `0x00000000` | `0x00000000` | R/W | 4.14.7 |
| `0x21BC` | HSCOEFF2 | `0x00000000` | `0x00000000` | R/W | 4.14.7 |
| `0x21C0` | HSCOEFF3 | `0x00000000` | `0x00000000` | R/W | 4.14.7 |
| `0x21C4` | HSCOEFF4 | `0x00000000` | `0x00000000` | R/W | 4.14.7 |
| `0x21C8` | HSCOEFF5 | `0x00000000` | `0x00000000` | R/W | 4.14.7 |
| `0x21CC` | HSCOEFF6 | `0x00000000` | `0x00000000` | R/W | 4.14.7 |
| `0x21D0` | HSCOEFF7 | `0x00000000` | `0x00000000` | R/W | 4.14.7 |
| `0x21D4` | HSCOEFF8 | `0x00000000` | `0x00000000` | R/W | 4.14.7 |
| `0x21D8` | SSSIZE | `0x00000000` | `0x00000000` | R/W | 4.14.6 |
| `0x2200` | VIDGAM0 | `0x00000000` | `0x00000000` | R/W | 4.15.2 |
| `0x2204` | VIDGAM1 | `0x00101010` | `0x00101010` | R/W | 4.15.2 |
| `0x2208` | VIDGAM2 | `0x00202020` | `0x00202020` | R/W | 4.15.2 |
| `0x220C` | VIDGAM3 | `0x00303030` | `0x00303030` | R/W | 4.15.2 |
| `0x2210` | VIDGAM4 | `0x00404040` | `0x00404040` | R/W | 4.15.2 |
| `0x2214` | VIDGAM5 | `0x00505050` | `0x00505050` | R/W | 4.15.2 |
| `0x2218` | VIDGAM6 | `0x00606060` | `0x00606060` | R/W | 4.15.2 |
| `0x221C` | VIDGAM7 | `0x00707070` | **`0x006F6F6F`** | R/W | 4.15.2 |
| `0x2220` | VIDGAM8 | `0x00808080` | `0x00808080` | R/W | 4.15.2 |
| `0x2224` | VIDGAM9 | `0x00909090` | `0x00909090` | R/W | 4.15.2 |
| `0x2228` | VIDGAM10 | `0x00A0A0A0` | `0x00A0A0A0` | R/W | 4.15.2 |
| `0x222C` | VIDGAM11 | `0x00B0B0B0` | `0x00B0B0B0` | R/W | 4.15.2 |
| `0x2230` | VIDGAM12 | `0x00C0C0C0` | `0x00C0C0C0` | R/W | 4.15.2 |
| `0x2234` | VIDGAM13 | `0x00D0D0D0` | **`0x00CFCFCF`** | R/W | 4.15.2 |
| `0x2238` | VIDGAM14 | `0x00E0E0E0` | **`0x00DFDFDF`** | R/W | 4.15.2 |
| `0x223C` | VIDGAM15 | `0x00F0F0F0` | `0x00F0F0F0` | R/W | 4.15.2 |
| `0x2240` | VIDGAM16 | `0x00FFFFFF` | `0x00FFFFFF` | R/W | 4.15.2 |
| `0x2250` | GFXGAM0 | `0x00000000` | `0x00000000` | R/W | 4.15.3 |
| `0x2254` | GFXGAM1 | `0x00101010` | **`0x000F0F0F`** | R/W | 4.15.3 |
| `0x2258` | GFXGAM2 | `0x00202020` | **`0x001F1F1F`** | R/W | 4.15.3 |
| `0x225C` | GFXGAM3 | `0x00303030` | **`0x002F2F2F`** | R/W | 4.15.3 |
| `0x2260` | GFXGAM4 | `0x00404040` | **`0x003F3F3F`** | R/W | 4.15.3 |
| `0x2264` | GFXGAM5 | `0x00505050` | **`0x004F4F4F`** | R/W | 4.15.3 |
| `0x2268` | GFXGAM6 | `0x00606060` | **`0x005F5F5F`** | R/W | 4.15.3 |
| `0x226C` | GFXGAM7 | `0x00707070` | **`0x006F6F6F`** | R/W | 4.15.3 |
| `0x2270` | GFXGAM8 | `0x00808080` | **`0x007F7F7F`** | R/W | 4.15.3 |
| `0x2274` | GFXGAM9 | `0x00909090` | **`0x008E8E8E`** | R/W | 4.15.3 |
| `0x2278` | GFXGAM10 | `0x00A0A0A0` | **`0x009E9E9E`** | R/W | 4.15.3 |
| `0x227C` | GFXGAM11 | `0x00B0B0B0` | **`0x00AEAEAE`** | R/W | 4.15.3 |
| `0x2280` | GFXGAM12 | `0x00C0C0C0` | **`0x00BEBEBE`** | R/W | 4.15.3 |
| `0x2284` | GFXGAM13 | `0x00D0D0D0` | **`0x00CECECE`** | R/W | 4.15.3 |
| `0x2288` | GFXGAM14 | `0x00E0E0E0` | **`0x00DEDEDE`** | R/W | 4.15.3 |
| `0x228C` | GFXGAM15 | `0x00F0F0F0` | **`0x00EEEEEE`** | R/W | 4.15.3 |
| `0x2290` | GFXGAM16 | `0x00FFFFFF` | **`0x00FDFDFD`** | R/W | 4.15.3 |
| `0x2300` | DLSTS | `0x08000000` | **`0x00800000`** | RO | 4.13.20 |
| `0x2304` | DLLCTRL | `0x00000000` | `0x00000000` | R/W | 4.13.21 |
| `0x2308` | DVLNUM | `0x00000000` | **`0x000000E2`** | RO | 4.13.15 |
| `0x230C` | DUCTRL | `0x00000000` | `0x00000000` | R/W | 4.13.2 |
| `0x2310` | DVECTRL | `0x00000000` | **`0x02830002`** | R/W | 4.13.9 |
| `0x2314` | DHDET | `0x00000000` | **`0x00500230`** | R/W | 4.13.10 |
| `0x2318` | DVDET | `0x00000000` | **`0x00030283`** | R/W | 4.13.11 |
| `0x231C` | DODMSK | `0x00000000` | `0x00000000` | R/W | 4.13.12 |
| `0x2330` | CSC01 | `0x0000012A` | `0x0000012A` | R/W | 4.16.2 |
| `0x2334` | CSC02 | `0x000951CB` | **`0x00095199`** | R/W | 4.16.3 |
| `0x2338` | CSC03 | `0x003BBFC9` | **`0x0039879C`** | R/W | 4.16.4 |
| `0x233C` | CSC04 | `0x0010E92A` | **`0x0010292A`** | R/W | 4.16.5 |
| `0x2340` | CSC05 | `0x00000000` | `0x00000000` | R/W | 4.16.6 |
