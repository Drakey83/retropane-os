# PXA27x USB device controller (UDC) on the X51v

The X51v's USB sync cable and cradle connect to the PXA27x's built-in USB 1.1
full-speed device controller. RetroPane drives it to appear on any PC as
standard USB classes (DESIGN.md §10b, ADR-0012).

Evidence key: **(M)** PXA27x developer's manual register model as used by the
Linux `pxa27x_udc` driver (read for facts only, as with the other reference
drivers); **(A)** AxDroid's X50/X51 board file; **(D)** measured on the X51v
by `rp-probe` (`probe-2026-10-11.md`); **(T)** Toradex's PXA27x DMA library
documentation (its request-number table); **(U)** measured on the X51v by the
item 74 work (`cargo xtask usbbench`, 2026-10-16).

## Board wiring

| Signal | Where | Meaning | Confidence | Evidence |
|---|---|---|---|---|
| USB cable detect | GPIO14, input (AxDroid's guess) | read **1** on the probe run (docked, as WM left it) but **0** under RetroPane while docked and enumerated. So it is not a plain cable-present level, or needs something WM sets up (a CPLD rail? a comparator?). Again 0 on 2026-10-16 with the PC configured (the loader's status line "cable 0 configured yes" after a soft reset), and every boot in the cradle since (2026-10-16): the loader's cable label shows this unproven reading, not a fault. WM enables both edges on it as an interrupt and as a wake source (`GRER0`/`GFER0`/`PWER` bit 14), so it does matter to WM | open | (A), (D), real X51v (2026-10-11) |
| D+ pull-up ("connect") | **none found: probably hard-wired.** **But a disconnect can be made without it (2026-10-16, `rp-unplug` run 3): the PXA27x's own host controller, given port 2's transceiver (`UP2OCR.HXS`), drives SE0 with a port reset and the PC sees an unplug; see Open questions, T4.** `rp-reconnect` (2026-10-11) tried, with the UDC enabled and the PC idle: GPIO2 low→high, GPIO2 as input→output high, `UP2OCR` DPPUE off→on, DPPDE on→off, CPLD `0x1C` bit 3 off→on, UDE off→on, and CPLD bit 3 + UDE together. Not one produced a bus reset or a SETUP within 3 s: the PC never saw a disconnect. `UP2OCR` read `0x00020020` with the UDC on (HXOE and bit 5). Next: forcing SE0 through `UP2OCR`'s output override, and a PC-side device restart | open | real X51v |
| (earlier guess) GPIO2, output, high | the PC enumerated the device with GPIO2 high, but **never noticed a disconnect** when GPIO2 went low (or the UDC was disabled): every run needed a cable replug. So GPIO2 is not (only) the pull-up control; AxDroid's board file left `gpio_pullup` unset too. Candidates: a CPLD bit (docs/hw/cpld.md), `UP2OCR.DPPUE` with the internal transceiver | open | real X51v (2026-10-11) |
| Transceiver | **port 2's, output enabled: `UP2OCR` = `0x00020000` (HXOE) as WM leaves it** | with HXOE cleared the PC saw the attach (a bus reset) but no SETUP ever arrived; with it set, enumeration worked. The driver sets it | confirmed | real X51v (2026-10-11) |
| UDC clock | `CKEN` bit 11 | on as WM left it | confirmed | (D) `CKEN 0x00D91AA3` |
| Data pins | dedicated USB client pins | no `GAFR` setting needed | likely | (M) |

## Registers (base `0x40600000`)

| Register | Offset | Meaning | Confidence | Evidence |
|---|---|---|---|---|
| `UDCCR` | `0x000` | control: `[0]` UDE enable, `[1]` UDA active (read), `[2]` UDR resume, `[3]` EMCE endpoint memory configuration error, `[4]` SMAC switch endpoint memory to the active configuration, `[7:5]` AAISN, `[10:8]` AIN, `[12:11]` ACN active configuration/interface/alternate (read), `[16]` DWRE, `[31]` OEN. Writes must only carry OEN, SMAC, UDR and UDE (read-modify-write with the others masked off) | likely | (M) |
| `UDCICR0` | `0x004` | interrupt enables, 2 bits per endpoint 0, A–O: `[0]` packet complete, `[1]` FIFO error | likely | (M) |
| `UDCICR1` | `0x008` | the same for P–X, plus `[27]` reset, `[28]` suspend, `[29]` resume, `[30]` SOF, `[31]` configuration change | likely | (M) |
| `UDCISR0` / `UDCISR1` | `0x00C` / `0x010` | interrupt status, same layout as the enables; write 1 to clear | likely | (M) |
| `UDCFNR` | `0x014` | frame number, 11 bits: the PC's own millisecond count. The OS takes "stands still" as "the cable is out" (`link::Cable`), since `configured` and the port's DTR stay set after the cable is pulled (X51v, `today-0303`, 2026-12-27: pings to nobody for the rest of the run). That it stands still with the cable out is not seen on the X51v yet | likely | (M) |
| `UP2OCR` | `0x020` | port 2 transceiver control: `[26:24]` SEOS (0 = on-chip transceiver; 2/4/6 = device controller through GPIO pads / external OTG transceiver / external charge pump; odd values the host controller), `[17]` HXOE transceiver output enable, `[16]` HXS output select (0 device, 1 host), `[7:6]` D−/D+ pull-up bypass, `[5:4]` D−/D+ pull-up enable, `[3:2]` D−/D+ pull-down enable, `[1:0]` charge pump. Reset: HXOE = HXS = 1, all resistors off. **WM leaves it `0x00020000`: on-chip transceiver, device output, and no on-chip D+ pull-up, yet the PC enumerates the device: the X51v has an external D+ pull-up resistor** (no software control found, see wiring) | confirmed (manual + measured) | PXA27x manual §12.5.2–12.6.3, real X51v |
| `UDCCSR0` | `0x100` | endpoint 0 control/status, see below | likely | (M) |
| `UDCCSRx` | `0x100 + 4x` | endpoint x = 1..23 (A..X) control/status | likely | (M) |
| `UDCBCRx` | `0x200 + 4x` | bytes in the OUT FIFO (`[9:0]`) | likely | (M) |
| `UDCDRx` | `0x300 + 4x` | FIFO data: 32-bit accesses for whole words, 8-bit accesses for the remainder | likely | (M) |
| `UDCCRx` | `0x400 + 4x` | endpoint x configuration, see below | likely | (M) |

### `UDCCSR0` (endpoint 0)

| Bit | Name | Meaning |
|---|---|---|
| 0 | OPC | OUT packet (or SETUP) complete; write 1 to clear |
| 1 | IPR | IN packet ready: set by software to send a short (incl. zero-length) packet; a full 16-byte FIFO is sent without it |
| 2 | FTF | flush the transmit FIFO |
| 3 | DME | DMA enable |
| 4 | SST | a STALL was sent; write 1 to clear |
| 5 | FST | force STALL |
| 6 | RNE | receive FIFO not empty |
| 7 | SA | SETUP active: the FIFO holds an 8-byte SETUP packet; write 1 (with OPC) to clear once read |
| 8 | AREN | ACK response enable (acknowledges the status stage of SET_CONFIGURATION / SET_INTERFACE) |
| 9 | ACM | ACK control mode |

Endpoint 0's FIFO is 16 bytes. A SETUP packet is detected by SA, OPC and RNE
all set, read as two 32-bit words, then acknowledged by writing SA | OPC.

### `UDCCSRx` (endpoints A–X)

| Bit | Name | Meaning |
|---|---|---|
| 0 | FS | FIFO needs service (IN: read the same as BNF in every probe state, (U)) |
| 1 | PC | packet complete; write 1 to clear. With two buffers it says only that *a* packet completed |
| 2 | TRN | Tx/Rx NAK |
| 3 | DME | DMA enable: the endpoint drives its DMA request. Every write sets or clears it, so writes made while DMA serves the endpoint must carry it |
| 4 | SST | a STALL was sent; write 1 to clear |
| 5 | FST | force STALL (preserve on writes) |
| 6 | BNF / BNE | IN endpoint: buffer not full; OUT endpoint: buffer not empty. Reads 0 while the endpoint isn't active, which once looked like "full" (it was the interface problem below, not this bit). Double buffered, IN: 1 while a buffer is free and no short packet waits (table below) |
| 7 | SP | short packet. IN: set by software to send a short packet. OUT: set by the hardware while the packet being read is shorter than the maximum ((U): thousands of 31-byte command blocks read by it, none misread) |
| 8 | FEF | flush the FIFO |
| 9 | DPE | data packet error |

Writes carry only the bits being acted on (plus DME/FST to keep them). An IN
packet of the full maximum size is sent when the FIFO fills; a shorter one
needs SP. An OUT packet is read from `UDCBCRx`/`UDCDRx`, then released with PC.

### `UDCCRx` (endpoint configuration)

| Bits | Field | Meaning |
|---|---|---|
| 0 | EE | endpoint enable |
| 1 | DE | double buffering: two packet buffers (accepted for the four 64-byte bulk endpoints, no EMCE, (U)) |
| 11:2 | MPS | maximum packet size |
| 12 | ED | direction: 1 = IN |
| 14:13 | ET | type: 1 isochronous, 2 bulk, 3 interrupt |
| 18:15 | EN | USB endpoint number |
| 21:19 | AISN | alternate setting |
| 24:22 | IN | interface number |
| 26:25 | CN | configuration number |

The endpoint table is fixed while the UDC is enabled: every endpoint, with the
configuration, interface and alternate setting it belongs to, is written
before UDE is set, and EMCE reports a table the hardware can't fit.

**Only the active interface's endpoints work** (confirmed on the real X51v):
with a CDC-ACM device's bulk pair in interface 1 the port opened but no
bulk data moved either way; the table therefore puts every endpoint in
interface 0 (the descriptors still say interface 1, which the host uses).
Linux's PXA27x driver does the same ("multiple interfaces are really broken
on the pxa") and gives each endpoint a distinct number.

## Behaviour

| Behaviour | Confidence | Evidence |
|---|---|---|
| **SET_ADDRESS, SET_CONFIGURATION and SET_INTERFACE are handled by the hardware.** Software sees a configuration-change interrupt (`UDCISR1[31]`), reads the new numbers from `UDCCR`, acknowledges with `UDCCSR0` AREN (plus ACM), and sets `UDCCR` SMAC | likely | (M) |
| GET_DESCRIPTOR, GET_STATUS and class requests (CDC line coding etc.) reach software as SETUP packets on endpoint 0 | confirmed | (M), real X51v: enumerated, 53 SETUPs answered |
| **Host-to-device requests (with or without a data stage): software sends the zero-length status IN by setting IPR** after clearing SA/OPC (and reading any OUT data). Measured: a driver that set IPR got the port opened by Windows (DTR arrived twice); one that didn't failed on opening with "a device attached to the system is not functioning". (A reading of (M)'s interrupt-driven code had suggested the opposite; the device decides.) | confirmed | real X51v (2026-10-11, two runs) |
| GPIO2 = 1 (output) and GPIO14 = 0 (input) while docked and enumerated under RetroPane, with WM's edge set-up still in place (`GRER0`/`GFER0` bit 14 set) | confirmed | probe via the loader, 2026-10-12 (`GPLR0` 0x057403FE, `GPDR0` 0xF3FB861C) |
| GPIO14 reads **0 with no USB host connected** and the device still charging from the cradle's power; with the cradle's USB reseated in the PC, the PC enumerated the device | likely (the reading during enumeration wasn't captured) | real X51v |
| Bus reset raises `UDCISR1[27]`; software flushes endpoint 0 (FTF, OPC) and returns to idle | likely | (M) |
| Enable order: interrupts masked, UDE clear, endpoint table written, UDE set, then EMCE checked | likely | (M) |
| **Composite device (ADR-0014):** endpoints 4 (bulk OUT) and 5 (bulk IN) carry USB mass storage in descriptor interface 2; like the serial data pair they sit in interface 0 of the hardware endpoint table (only the active interface's endpoints work). Device class 0xEF/02/01 with an IAD over interfaces 0-1, `bcdDevice` 26.01 so Windows re-enumerates | emulator; device pending | ADR-0014 |
| **MTP layout (ADR-0037, built 2026-10-25):** the serial port (interfaces 0-1) + MTP (descriptor interface 2: vendor class 0xFF/0xFF/0x00, string 5 "MTP"), its bulk pair on the drive's endpoints 4 OUT / 0x85 IN (slots D/E), its events on interrupt IN 0x86 (slot F, 32 bytes, every 6 ms), all in interface 0 of the hardware table as before. `bcdUSB` 2.01 (a BOS descriptor holding Microsoft's OS 2.0 capability) and `bcdDevice` 26.02; Microsoft OS 1.0 string 0xEE and extended compatible ID, and the OS 2.0 set, name interface 2 "MTP" (vendor code 0x52). MTP's halt (`FST` on slots D and E, kept on every status write until the host's CLEAR_FEATURE, then `SST` cleared) | emulator: modelled (rp-v0.31.0), `emu-mtp` passes (all four of Microsoft's descriptors read, the interface bound, MTP end to end; a Mac-like host gets the drive). Found there: a control reply that fills its request exactly (the compat ID's 16-byte header) must end without a zero-length packet (USB 2.0 8.5.3.2); the driver sent one, which waited in the FIFO and answered the next request; fixed and host-tested. Device pending: the first run records which of Microsoft's descriptors Windows reads, on every connection or once (`Udc::ms_seen`) | ADR-0037 |
| A bus reset's endpoint 0 clean-up (`FTF`, `OPC`) must not clear the `OPC` of a SETUP that has already arrived (`SA` set): that is the first request, lost. Real hosts wait 10 ms after a reset, so it's a race only with a slow driver poll or an impatient host | likely | emulator (rp-v0.8.0 model), driver test |
| **IN data waits until a PC program reads the port.** While the device is configured but no program has the port open, Windows issues no IN requests: whatever the device queues stays queued. A device that keeps writing (the loader's once-a-second READY) fills its own ring; after an hour idle, 36 stale lines and one torn one poured out when the port was next opened, and the reply to the first frame was cut short | confirmed | real X51v, 2026-10-12 (idle-put log) |
| **One packet in flight per endpoint** (single-buffered; with `DE` see "Throughput" below). The next IN packet may be written only after the previous one's packet-complete event (`UDCISR0` bit 0 for endpoint 0, `UDCCSRx.PC` for A–X), the moment an interrupt-driven driver would run. IPR/BNF alone don't prove a packet has left (a short packet doesn't fill the FIFO) | likely: (M)'s driver only writes from those events; a polled driver that didn't wait is the leading explanation for the "Device Descriptor Request Failed" seen on the device | (M), real X51v |

## Throughput: double buffering, DMA, interrupts (item 74)

Measured on the X51v (U) by the loader under test from RAM; numbers in
`perf.md`. Linux's driver uses neither ("No use is made of UDC's double
buffering either", and no DMA), so none of this came from it.

| Behaviour | Confidence | Evidence |
|---|---|---|
| **Double-buffered IN, `BNF`:** with `DE`, the mass storage IN endpoint (flushed between steps with `FEF`) read `UDCCSRx` 0x43 empty, **0x43 after one full packet** (FS, PC, BNF: a buffer free), **0x02 after two** (full), **0x02 after one short packet** (12 bytes + SP: nothing may go in behind it), 0x02 after a full and a short one. So `BNF` alone says when an IN write is safe | confirmed | (U) probe, 2026-10-16 (three runs, same values) |
| **Double-buffered OUT: the status and count can still be changing when a packet completes.** Reading `UDCBCRx` as soon as PC appeared gave a short count for a full packet: the driver released it unread and the bytes were lost (the PC's write completed, the device counted ~1 KB of a 921 KB frame). Fix: read status and count until two reads agree, and take a full packet's size from SP (clear = 64). Since then: 0 mismatches and 0 bad command blocks in 80 MiB; 0-6 unsettled reads per trial caught | confirmed | (U) trials 2-9 and the soak |
| **DMA request lines: endpoint 0 is request 24, slot A 25, slot x 24 + x** | confirmed for slots B-E | (T); (U): requests 26-29 moved data both ways, checked byte for byte |
| **OUT by DMA needs no CPU per packet:** with `DME` set and a channel armed on the FIFO (32-byte bursts, 32-bit width), 64 KiB of full packets arrived in 61 ms with the CRC right; afterwards `UDCCSRx` read 0x8 (DME only): the DMA reading a packet to its end releases it | confirmed (full packets; a short packet by DMA not tried) | (U) |
| **IN by DMA:** full packets go to the host by themselves as the DMA fills the buffers (both buffers kept full); 64 KiB in 57 ms, every byte checked; afterwards PC and TRN set. A partial last packet needs SP from software | confirmed (whole packets) | (U) |
| **The CPU keeps one IN packet in flight.** An early run streaming CPU writes into both IN buffers saw Windows time out and reset the device during drive reads (14 resets), but that run also had the OUT race above (6 mismatched counts), which explains resets by itself; streaming wasn't retried. The drive's blocks go by DMA (both buffers) and the CPU writes only command replies and the status, after the DMA's last packet (waiting for `BNF`, not for a packet-complete that may already have come) | likely | (U) |
| **The USB client interrupt is PXA27x source 11**; `UDCISR0` bit 2x is slot x's packet complete. With those enabled the waiting loader sleeps until the PC sends or takes a packet: idle round trip median 1,170 to 292-334 us | confirmed | (U) |
| **Windows moves at most 128 blocks (64 KiB) per READ(10)/WRITE(10)** to this full-speed drive | confirmed | (U) `udc stats` "largest transfer" |
| Windows sometimes refuses to reopen the serial port for a moment after a program closed it ("access denied"): xtask's scripts retry the open | likely | (U) the first of several back-to-back commands died right after finding the port |

Measured on the X51v on 2026-12-28, the cards as PC drives at our loader,
files read by the PC: the SD card 1,118 KB/s (twice the same), the CF card
990 and 1,005 KB/s. Dell's plain transfer over the cable gave 757 KB/s
(`docs/drivers/usb-pc.toml`). That is another kind of transfer, so it is a
finding, not a comparison: the record waits for the same one of ours.

## The X50v (2026-11-13: first run, and Dell's X50v USB driver read)

Facts for the X50v port (R193); every row names the unit. The X51v's
rows above are unchanged.

| Fact | Status | Source |
|---|---|---|
| **X50v, Windows Mobile 2003:** the loader (the CF card's copy, started by HaRET from the CF card; the 4 GB SDHC card is unreadable under Windows Mobile 2003) runs and draws its screen, but USB never enumerates: `cable 0 configured no open no`, `usb resets 30 setups 0`, the layout fallback alternating both layouts; the PC listed no new device. The PC's hub sees a device (it resets the port) but no SETUP reaches the UDC: the X51v's "transceiver not driving for the device" symptom (`HXOE` off, 2026-10-11) | confirmed (X50v) | the photo, 2026-11-13; the PC's device list |
| The boot left no card log: the loader (before 2026-11-13) wrote the card log only for an image's run; its own start-up stayed in RAM and on screen (the start-up log below fixes it) | confirmed | `rplog/index.txt` on the CF card read on the X51v (newest gpubench-0137) |
| **Dell's X50v USB driver switches CPLD `0x1C` bit 3 itself:** on when its cable check says attached, off when not and at its power-down (`usbfndrv` `0x257abf0`, `0x257b390`, through `0x257b45c`; Windows Mobile's shared shadow at `0xAC001320`, as on the X51v). AxDroid's X50 board file sets the same bit at boot ("USB power?") | likely (X50v; code) | (D) `usbfndrv.dll` of `WM50_K_A12_X50v` (a WM6.5 ROM built on Dell's X50v A12; romdump reads its StrataFlash layout since 2026-11-13); AxDroid `aximx50.c` |
| Dell's X50v USB driver turns the USB client clock on itself (`CKEN` bit 11, mapping `0x41300000`) and steps power through `KernelIoControl` `0x010100A0` / `0x010100A4` (`0x257a3b8`, `0x2578fe4`); the X51v A08 driver does neither (89 of its 347 functions identical to the X50v's) | likely (X50v; code) | (D) the same two drivers, `tools/rea/fdiff.py` |
| **The X51v's own driver (a08) switches CPLD `0x1C` bit 3 too:** `0x23b93dc` sets or clears slot 7 mask 8 (read in the machine code); on when its cable check says attached, off when it says not (`0x23b8bd8`) and at its power-down (`0x23b9310`) | confirmed (X51v; code); what it saves is not measured | (D) `usbfndrv.dll` a08, 2026-12-25 |
| **CPLD `0x1C` bit 3 off with the USB cable in, on this X51v: no harm seen, and the PC sees nothing** (`rp-reconnect`, 2026-10-11, the D+ row above: off and on, alone and with `UDE`; no bus reset, no SETUP). It shares its register with Wi-Fi's step 2 (bit 0), the codec's power (bit 1) and bit 2 (unknown); a change through the shadow leaves them as they are. `rp-power` puts it back as found, and after a crash the loader does (`board::CPLD1C_BITS`) | confirmed (X51v) for the switch; the put-back is code, its X51v run to come | (U) |
| Neither driver writes `UP2OCR`, and neither kernel (the X51v's OAL, the X50v A12 `nk.exe`) names the UDC block's address as a literal: the transceiver set-up Windows Mobile leaves is not found in code yet | open | (D) a search of both drivers and both kernels |

**The lead (unproven):** the loader keeps CPLD `0x1C`'s bits as Windows
Mobile left them (quality audit C39) and never sets bit 3 itself. If
Windows Mobile 2003 on the X50v had it off when HaRET started, the X50v's
USB path is unpowered under the loader. Not yet told apart from the
transceiver (`UP2OCR`) and the X50v's cable-detect pin. The X50v's own
Windows Mobile 2003 driver is not read (only Dell's later X50v build), and
its shadow may not be where the WM5 builds keep it.

**The loader's start-up log (built 2026-11-13, emulator-proven, run on
the X50v the same day):** at its first start after HaRET the loader now keeps
its own log on the cards (`rplog/`, a run slot named `loader`, read with
`cargo xtask cardlog loader <n>`; `hal/x51v/src/bootlog.rs`, the sheet
`docs/research/sheets/r193-loader-startup-log.md`). It reads only:

- before its first register write: `CKEN`, `PSSR`, `GPLR0-3`, `GPDR0-3`,
  every `GAFR` word, `GRER`/`GFER`/`PWER` (the `diag` whitelist), with
  `CKEN` bit 11 named (on or OFF) and GPIO14 and GPIO2 decoded;
- `UDCCR`, `UP2OCR` (decoded: `HXOE`, `HXS`, `SEOS`, the resistors) and
  `UP3OCR` before its first write to the controller (read with the
  client clock on, which `take_udc` turns on; a gated unit's read is
  undefined);
- the CPLD shadow table at `0xA8001320` raw before adoption and the
  verdict (Windows Mobile's, RetroPane's, or the defaults with the
  reason), every CPLD register as read on the bus, and `0x1C` on the
  bus, in Windows Mobile's slot, as kept and in the board record, bit 3
  named in each;
- then a line per USB change (resets, setups, configured, port open, the
  cable pin, the layout; bursts closer than 50 ms share a line), the
  fallback and "PC silent" replugs, and every 10 s `UDCCR` and `UP2OCR`
  again; queued in RAM and written when USB has been quiet 100 ms;
  closed when the PC configures the device, after 5 minutes, or when a
  run starts.

In the emulator (`cargo xtask emu-cardlog`, 2026-11-13) the log is the
same on both cards and closes at the PC's configuration with 14 sector
writes, none refused. On the X50v the same day it ran 5 minutes, 89 sector writes,
none refused (below).

**The X50v's start-up log (2026-11-13, `loader-0001` on the CF card,
`local/cardlog/loader-0001.txt`):**

| Read | X50v | The working X51v | Meaning |
|---|---|---|---|
| `UP2OCR` | `0x00020000` (`HXOE`), all 5 minutes | `0x00020000` | the transceiver set-up is the same: ruled out |
| `UDCCR` | UDE on (beats) | on | the controller runs |
| `CKEN` bit 11 as found | off | (on under WM5) | Windows Mobile 2003 left the client clock off; the loader turns it on |
| CPLD `0x1C` | bus 0000, WM slot 0004, kept 0004: bit 3 off | bit 3 not needed (pull-up hard-wired) | the lead stands |
| CPLD shadow at `0xAC001320` | valid, taken as Windows Mobile's | the same place | Windows Mobile 2003 keeps it where WM5 does |
| GPIO14 (the X51v's cable pin) | 1 at start, 0 from 1.7 s on, cable attached | 1 with the cable | not the X50v's cable pin |
| USB | 0 setups; 37 resets, one per loader replug (plus 2 at start) | setups within a second | the resets are the loader's own SE0 unplugs: the PC most likely never saw an attach |

The likely cause is the D+ pull-up: hard-wired on the X51v, switched on
the X50v by CPLD `0x1C` bit 3 (Dell's X50v driver sets it with the cable,
AxDroid's X50 board file at boot). The earlier reading in the first row
("the PC's hub sees a device") is withdrawn: the resets are explained
without the PC. Not proven until bit 3 is set in a watched run.

**The bit 3 run (built 2026-11-13, emulator-proven; not yet run on the
X50v; sheet `docs/research/sheets/r193-x50v-cpld1c-bit3.md`):** the CF
card's `RetroPaneX50v` folder boots the same loader with
`rp.x50v-usb-bit3` on HaRET's command line (ATAG list, `r2`; the X51v's
`RetroPane` folder passes an empty one). At its first start the loader
logs the command line, sets CPLD `0x1C` bit 3 at 30 s through the shadow
(Windows Mobile's slot and the board record follow, so a return keeps it)
and replugs; the start-up log adds a line per GPIO level change (a pin
that changes 8 times is called noisy and dropped) and the `GPLR` words
every 10 s, to find the X50v's cable pin from a cable pull.

**Proven on the X50v (2026-11-13, `loader-0002`; report
`docs/reports/runs/2026-11-13-loader-0002-x50v-bit3.md`): CPLD `0x1C`
bit 3 is the X50v's USB switch** (most likely its D+ pull-up). Bit 3 off
for 30 s: 0 setups, as before. Bit 3 on at 30.764 s (`0004 -> 000C`),
replug at 30.920 s, the first SETUP at 32.951 s, configured at 33.137 s;
the PC listed the loader's serial port. A cable pull and replug at about
2 minutes: the PC dropped the device and took it back with no software
step on the X50v, so bit 3 can stay on (Dell clears it on detach; not
needed for the link). Still open: the X50v's cable pin (the log closed at
configuration, before the pull; GPIO14 fell at 1.3 s with the cable in,
so it isn't it), and the drive layout (the PC took the serial-only
fallback).

**The X50v's cable and power pins (2026-11-13, `rp-storfast` C9 with
`RP_STORFAST_CABLE`, storfast-0002 on its cards; reads only):**
- **GPIO11 is the external power:** it went 0 -> 1 when the user unplugged
  the cradle's power with the X50v left in, and back to 0 when the user
  plugged it in again. 0 means power in. Nothing else moved.
- **GPIO14, 86 and 87 follow the cradle:** when the X50v was lifted out of
  its cradle (USB, power and serial gone at once), all three went 0 -> 1,
  as did GPIO11; when it went back in, all went back to 0. GPIO14 is the
  X51v's cable pin with the **opposite polarity**: 0 means connected. That
  is why the loader's band said `cable 0` on the X50v. The loader now reads
  it inverted on a unit that `board::unit` names the X50v. GPIO86 and 87
  are most likely the cradle's own presence or serial pair; not settled.
- Not told apart yet: USB alone against the cradle (the user can't reach
  the USB plug at the PC; a bare sync cable would separate them).

**The handover's stale configuration error (2026-11-13, X50v, loader-0002
and -0003):** Windows Mobile 2003 in its cradle with ActiveSync connected
hands over `UDCCR` `0x808`: EMCE set by its own session. The loader's
enable checked EMCE after setting UDE and took the leftover flag for its
own table's fault, so USB never came up ("USB unavailable"). The driver
now writes EMCE back (write-one-to-clear) before the table when it is
found set; with that the PC configured the X50v at 1.4 s (loader-0003).
Not seen on the X51v (WM5 left `0x800` or 0).

## Open questions

### The first enumeration after a hand-over from Windows Mobile (2026-10-16)

**Symptom.** After a soft reset (Windows Mobile boots, HaRET starts the
card's loader) Windows often doesn't configure the serial + drive device:
the loader counts resets and SETUPs (2026-10-16: 11 resets, 34 setups;
2026-10-15 after a watchdog reboot: 27 resets, **0** setups) and after 25 s
falls back to the serial-only layout, which Windows takes at once. After an
image runs and returns, the composite device is configured every time.

**Windows' side** (Kernel-PnP and DeviceSetupManager logs, read without
admin; `Get-PnpDevice` arrival times):

| When | What Windows logged |
|---|---|
| 10-16 05:43:36 (a soft reset) | the composite "surprise removed, missing on the bus"; removal of its drive interface (`MI_02`) **vetoed** (open handles) |
| 05:43:48-05:45:29 | **7 cycles of "Unknown USB Device (Device Descriptor Request Failed)"** (`VID_0000&PID_0002`, Code 43), one every 15-17 s, each "failing" then "missing on the bus"; then nothing for 7 minutes: Windows stopped trying |
| 10-15 12:34, 12:39, 12:46, 13:04 | the same: the composite gone, then 6-7 descriptor-failure cycles ~15 s apart, then silence |
| 10-16 07:09:28-07:09:42 | Windows Mobile's own device (`VID_413C&PID_4011`, "Windows Mobile Remote Adapter") arrives and leaves (HaRET) |
| 07:09:42-07:12:03 | nothing logged: no descriptor-failure device, no RetroPane device (the loader's 11 resets / 34 setups fall in here) |
| 07:12:03 | serial-only `USB\VID_1209&PID_0001\RP26-0001` (COM3) arrives: the fallback |
| **07:12:15** | COM3 leaves and the **composite's two drives arrive in the same second**: after a disable/enable of the UDC (most likely `drive on`, which switches back from the fallback), Windows configured the composite at the first try |
| 07:12:48-07:13:14 | an image runs (the drives fail), the loader returns, the composite is configured again |

So the composite layout itself isn't what Windows rejects (07:12:15, and
every image return); what fails is the loader's **first** UDC set-up after
Windows Mobile owned the controller, and the fallback works because it
**re-enables the controller**, not because of the layout.

**More device evidence (2026-10-16, loader from main 98ae4fa, docked in the
cradle).** After soft resets, two outcomes. (a) **11 resets, 34 setups,
identical on two separate boots**, then the serial-only fallback; COM3
12-80+ s later. Counts that repeat exactly point at a fixed sequence
failing at a fixed step, not at timing luck. (b) Once: **0 resets, 0
setups** for 2+ minutes: the PC never touched the device until the user
lifted the Axim out and re-docked it (a real disconnect), then COM3 in 16
s. That is hypothesis 2 below seen directly: Windows had given up on the
port before the loader came up.

A consequence for hypothesis 1: the fallback's disable/enable cures (a),
so the culprit can't be state that survives both an `enable` and the
loop's polling (`UP2OCR`, the `UDCCSRx` bits, `DRCMR`): those would still
be there at the second `enable`. What the first `poll` clears and the
second set-up never sees is the **pending status in `UDCISR0/1`** (and
anything the host itself remembers). `UP2OCR` stays the candidate for the
separate 0-setups case after a watchdog reboot.

**T1 result (2026-10-16 08:41-08:51, USB trace on the PC, Axim docked on
hub port 7).** `cargo xtask reboot-wm` reset the board (its first try on
the device: it works). Then:

| Time | Port 7 as the PC's hub saw it |
|---|---|
| 08:41:40.6 | **disconnect** (port status `0x100`: powered, nothing connected): a board reset takes the D+ pull-up away |
| 08:41:54.7 | connect (`0x101`); enumeration starts |
| 08:41:58.0 | enabled (`0x103`); Windows Mobile's "Remote Adapter" (`413C:4011`) configured |
| ~08:46 | the user starts the loader from Windows Mobile (HaRET) |
| 08:46-08:51 | **nothing**: no status change, no reset, no enumeration, no transfer error on port 7. Windows kept listing Windows Mobile's device as present and working; the loader showed 0 resets, 0 setups |

So **Windows never sees HaRET's hand-over**: the pull-up stays (hard-wired),
and Windows Mobile's device was idle, so no transfer failed and nothing made
the hub reset the port. The loader is invisible until something on the PC
talks to the old device and fails (outcome a: the hub's recovery resets
reach the loader) or the cable is re-plugged (outcome b). A board reset is
different: it **does** drop the pull-up (14 s disconnect), so the pull-up's
supply is switchable by something on the board.

Revised reading of outcome (a): the hub's resets are its *recovery of
Windows Mobile's device*, which re-reads the descriptors and finds a
different device (`1209:0001` instead of `413C:4011`); a fixed recovery
script failing the same way each time fits the identical 11 / 34 counts,
and the serial-only device appearing 12-80 s later, on Windows' schedule,
fits Windows giving the old device up and enumerating afresh. Not traced
yet (this run was outcome b).

**Fix direction.** The loader must make the PC see a disconnect at start,
as a board reset does. Candidates, each checked from the PC's side now
that T1 gives an observable (port status, or Windows Mobile's device
leaving): forcing SE0 through `UP2OCR`'s output override (the open item in
the wiring table), and the board power bits a reset clears (CPLD; GPIOs
for the USB transceiver's supply). `rp-reconnect` (2026-10-11) already
ruled out GPIO2, `UP2OCR` DPPUE/DPPDE, CPLD `0x1C` bit 3 and `UDE`. A PC-side
port cycle (`IOCTL_USB_HUB_CYCLE_PORT`, `pnputil /restart-device`) works
too but needs admin each time: a fallback, not the fix.

**T4 design: `rp-unplug`, the disconnect hunt (built 2026-10-16,
`cargo xtask emu-unplug` passes; not yet run on the device).** A new test image (test images ratchet freely; no loader bytes),
started by the loader with `cargo xtask load`, built on `rp-reconnect`:
it enables the UDC itself, then for each candidate applies it for 1 s,
undoes it, and counts the bus resets and SETUPs in the next 3 s (a real
reconnect makes the PC's hub reset the port within ~0.1 s). Results to the
screen and the run log; the PC watches the port at the same time
(Windows' device list once a second, optionally the T1 trace). The image
feeds the watchdog between candidates (the run takes ~80 s; the default
limit is 30 s).

Windows Mobile's own USB driver maps only the controller (its registry
entry: `MemBase` and `IoBase` both `0x40600000`, ROM A08 `default.hv`), so
a disconnect Windows Mobile could make goes through the controller, the
port 2 transceiver, or the shared CPLD table. Candidates, safest first,
each restored before the next:

1. **SE0 from the PXA27x's own host controller.** Port 2's transceiver can
   be switched to the USB host controller (`UP2OCR.HXS` = 1). With its
   clock on (`CKEN` bit 10) and port 2 powered, a root-hub port reset
   (OHCI `HcRhPortStatus[1]`, "set port reset") drives SE0 for ~10 ms,
   which overpowers the 1.5 kOhm pull-up: the PC's hub reads SE0 for more
   than 2.5 us as a disconnect. Then `HXS` back to 0 and the UDC enabled
   afresh. Repeated a few times in the 1 s window. The one candidate that
   needs no unknown board wiring.
2. **`UP2OCR`'s other transceiver bits**: the D+/D- pull-up bypass bits
   (`[7:6]`) and the transceiver output enable off (`HXOE` = 0) while the
   UDC is off (2026-10-11 tried `HXOE` only with the UDC on).
3. **CPLD bits Windows Mobile has set at hand-over whose purpose isn't
   known**, one at a time, cleared for 1 s and set again: `0x1C` bit 2,
   `0x14` bit 3, `0x1A` bits 1 and 2, `0x02` bits 0, 2-5 and 7. Never the
   known ones: SD power (`0x16` bit 0), CF (`0x16` bit 1, `0x10` bit 12,
   `0x18` bit 1), backlight (`0x18` bit 2), display (`0x12`), the reboot
   bit (`0x08`). A board reset clears them all and does disconnect, so the
   pull-up's supply may be one of them.
4. Only if 1-3 find nothing (a separate run, its own plan): GPIO outputs
   Windows Mobile leaves high in GPIO function, excluding GPIO99 (board
   reset) and every pin a RetroPane driver uses.

A candidate that switches off something else (the screen, the card) is
undone 1 s later; the image keeps going and the run log names the step.
What "found" means: bus resets in the 3 s after the candidate on the
device **and** the device leaving and coming back on the PC. Then: the
loader gets that disconnect at start (its `DETACH` window, which today
does nothing), proven over five hand-overs from Windows Mobile, and the
emulator models the same switch (the fork's host sees the disconnect).

**Run 1 on the device (2026-10-16 09:29-09:31), and what changed.** The
image started at 09:29:56 and its UDC was configured by Windows at once.
Windows logged **no removal of the device until 09:31:22**: none of the
candidates tried before the hang (the host controller's SE0, the
transceiver off, CPLD `0x1C` bit 2, `0x14` bit 3, perhaps `0x1A` bit 1)
made the PC see a disconnect. At 09:31:22, ~87 s in, the hardware watchdog
reset the Axim into **Dell's factory-restore prompt** (the user answered
No with the Mail button). The watchdog is fed for the run limit plus 30 s,
so the image stopped checking in ~27 s in: around clearing `0x14` bit 3 or
`0x1A` bit 1. A bus that stops answering (a chip powered off under a
screen write) can't be caught by the soft run limit. Windows Mobile then
booted over the run log, so the image's own lines were lost.

My error, and the class: `0x14` bit 3 is listed in `cpld.md` as "display
(guess)" and `0x1A` bit 1 as "battery / charger (guess)", yet the plan
called them "purpose unknown". A bit with any recorded owner, even a guess,
is not switched blind; a bit with none still risks the bus and is only
tried with watched, one per run. Run 2's image has the two transceiver
candidates only (`0x1C` bit 2 already showed nothing), writes the run log
before the screen, and stays well inside the run limit (~15 s). Still to
learn from run 2: whether the host controller saw the port at all (its port
status before and after the resets is printed); if it never saw the
connection, its reset drives nothing and the candidate is untested.

**Runs 2 and 3 (2026-10-16): found.** Run 3 waited before each candidate
until the PC had configured the device and sent nothing for 2 s, and
stamped each with its time:

| Candidate | PC's reaction in the 3 s after (1 s before: 0 resets, 0 setups) | Windows |
|---|---|---|
| **Host controller SE0 on port 2** (6.5 s in) | **2 resets, 32 setups**: a full enumeration of a new device; configured again | **"surprise removed, missing on the bus" at 11:14:43.58**, the only removal of the run, within a second of the step (the image's own start, ~6 s earlier, was a recovery without a removal) |
| `UP2OCR` 0 with the UDC off (13.7 s in) | 2 resets, 1 setup, **not configured** 3 s later | nothing logged |

The host controller's port 2 read `0x00010101` before (connected: our own
pull-up against the PC's pull-downs) and `0x00110103` after (reset done,
enabled): it drove the reset, and the PC's hub took the SE0 as an unplug.
Run 2 showed the same (2 resets, 32 setups) but overlapped the image's own
start. So **the X51v can make the PC see a disconnect without a pull-up
switch**: switch port 2's transceiver to the PXA27x's host controller
(`UP2OCR` = `HXS | HXOE | DPPDE | DMPDE`), bring the controller up (out of
`FHR` reset, `FSBIR`, ports out of sleep standby, `HcRhDescriptorA.NPS`,
an HCCA in RAM before it goes operational), set port 2's reset, then
switch back (`UP2OCR` = `HXOE`, controller held in reset) and enable the
UDC. Code: `boot/unplug`, `Rig::off`/`Rig::on` for `HostSe0`.

The transceiver-off step is no use: the PC never re-configured within 3 s.

**The fix (built 2026-10-16, emulator-checked, proven on the device: step B below).**
`Udc::unplug` (`drivers/pxa-udc/src/unplug.rs`, the measured sequence,
host-tested) runs in the loader through one helper, `replug`, everywhere
the loader presents the device: at start (in place of the `DETACH` wait,
which drove GPIO2 and did nothing) and at both layout switches (the
fallback and `drive on`), which had the same flaw: the controller off and
on is invisible to the PC. +368 bytes (rp-loader 116,276 → 116,644 of
118,784); ~155 ms more at start, spent with the PC ready to ask at once.
The emulator models the hard-wired pull-up and the unplug (retropane-qemu
branch `udc-unplug`, not yet released): `emu-usb`, `emu-loader`,
`emu-handover` and `emu-unplug` pass; with the unplug taken out of the
loader (mutant) `emu-usb` fails, the image's run log never coming back
over USB. Step A on the device (2026-10-16 12:01): the new loader sent from RAM
over the card's one: Windows removed the old device at 12:01:23.4 and had
the composite back ~2 s later (drive read, `udc stats`: 2 resets), so the
fix does no harm; it doesn't prove the unplug itself (a hand-over with the
PC's port open made Windows drop the device before the fix too).

**Step B, proven on the device (2026-10-16 12:04-12:13; the new loader on
the card, sha `9573c6be`):** five hand-overs from Windows Mobile
(`reboot-wm`, then the loader started from Windows Mobile, docked, no
re-plug). Each time Windows logged Windows Mobile's device (`413C:4011`)
removed the moment the loader started (12:05:45.8, 12:07:36.8, 12:09:07.3,
12:10:59.2, 12:13:10.2) and had the composite configured 0-3 s later; the
loader counted 2 resets each time, no fallback, the drive read. Before the
fix (T1, same morning) Windows Mobile's device stayed "present" for 5+
minutes and the loader saw 0 resets. The unplug also writes `UP2OCR`
whole (`HXOE` only), so the transceiver state a watchdog reboot can leave
(the 0-setup case) no longer survives either.

**The images too (2026-12-07, R572):** rp-today (the OS's dock link) and rp-usb still presented themselves by driving GPIO2 low for 200 ms, which does nothing here; after the loader's hand-over the PC kept the loader's device, and the OS's port came up only when Windows gave up on it by itself (the emulator, which models the hard-wired pull-up, never configured it: `cargo xtask emu-dock-clock`, 0 pings). Both now use the loader's SE0 unplug (`Udc::unplug`); rp-reconnect keeps GPIO2 as the experiment that ruled it out.

**Ranked hypotheses** (as first written, before T1: hypothesis 2 is now
the observed mechanism; hypothesis 1 is demoted, as nothing on the PC even
tried the loader).

1. **State Windows Mobile leaves in the controller** (lead). Every failure
   followed Windows Mobile (two soft resets, one watchdog reboot); every
   success followed a controller the loader itself had set up or turned
   off (image return, fallback, `drive on`). `Udc::enable` resets only
   part of the block: it clears `UDE`, writes the endpoint table and adds
   `HXOE` to `UP2OCR`, but
   - leaves `UDCISR0`/`UDCISR1` as found: a configuration-change status
     left pending would make the first `poll` run `config_change` with no
     request from the host (writes `AREN`, sets `SMAC`), and a stale
     endpoint 0 packet-complete would let `InData` send its next packet
     early (the "one packet in flight" row above);
   - leaves every `UDCCSRx` (A-X) as found: `DME` and `FST` bits that
     Windows Mobile's own function drivers set;
   - leaves `UP2OCR`'s other bits: after a full reset (the watchdog case)
     the register resets to `HXOE | HXS` (`0x00030000`, the host controller
     selected). If Windows Mobile hadn't set it up again before HaRET ran,
     the `HXOE` check passes and the device still can't answer: **27 resets
     and 0 SETUPs is exactly the symptom of the transceiver not driving
     for the device** (measured 2026-10-11 with `HXOE` off).
   Same class as the OS timer channel and GPIO edge state that survived
   earlier hand-overs (`docs/hw/emulator.md`) and as the CF slot ("whatever
   an earlier owner left is not trusted").
2. **Windows' retry budget while nothing answers.** The pull-up is
   hard-wired, so the PC sees a device attached all through Windows
   Mobile's boot and HaRET, while the UDC is off. Windows tries,
   fails, retries every ~15 s and gives up after about 7 tries (05:43,
   10-15 12:34-13:05); a port given up on is only retried after a real
   reconnect (2026-10-15: a different PC port was needed). It explains the
   silences and the port change, not why tries that reach a working loader
   fail; it makes any first-try failure (hypothesis 1) much costlier.
3. **The old composite device not yet gone.** Windows logs the drive
   interface's removal as vetoed at almost every hand-over (open handles:
   Explorer, the indexer). A device instance with the same ID
   (`5250323630303031`) that hasn't been torn down can block the new one;
   the serial-only layout has another ID (`RP26-0001`) and isn't blocked.
   Fits ADR-0014's 2026-10-15 case (Explorer open, ~20 MB written just
   before, 13 resets / 91 setups); no veto was logged before the 07:09 case.
4. *Unlikely:* a descriptor the host rejects (the composite was configured
   at once at 07:12:15); the loop stalling during start-up (the CF slot's
   408 ms power cycle on a retry would cost one try, not 25 s).

**Test plan** (each step one device run, only on approval; stop at the
first that settles it):

- **T1, PC side only, no new code.** Trace Windows' USB stack across one
  soft reset into the card's loader. In an *elevated* terminal:
  `logman create trace rp-usb -o %TEMP%\rp-usb.etl -ets -p Microsoft-Windows-USB-USBHUB3 0xffffffffffffffff 0xff`,
  then `logman update trace rp-usb -ets -p Microsoft-Windows-USB-UCX 0xffffffffffffffff 0xff`;
  soft reset the Axim (`cargo xtask reboot-wm` instead of the reset hole
  while docked: also that command's first try on the device) and wait for the loader's screen to say which layout
  Windows took; `logman stop rp-usb -ets`. The `.etl` is read without
  admin (`Get-WinEvent -Path ... -Oldest`). It shows, per reset, which
  request failed and how (timeout, STALL, short or garbled data) and
  whether Windows was still trying while the loader was up. Timeouts or bad
  data while the loader runs → hypothesis 1; no tries reaching the loader
  until the fallback → 2; enumeration done but no driver → 3.
- **T2, what Windows Mobile leaves.** Add the UDC to `rp-probe` (it runs
  from HaRET, as Windows Mobile left the hardware, as on 2026-10-11):
  `UDCCR`, `UDCISR0/1`, `UDCICR0/1`, `UP2OCR`, every `UDCCSRx` and
  `UDCCRx`, `DRCMR` 24-47. Once after a soft reset, once after a watchdog
  reboot. A test image: no loader bytes.
- **T3, the fix (proposed, not built).** `Udc::enable` takes the block
  from a known state instead of patching what it finds: `UP2OCR` written
  whole (`HXOE` only: Windows Mobile's own value), `UDCISR0/1` cleared
  (write all ones), every endpoint's `UDCCSRx` flushed with `DME` and
  `FST` off, all before `UDE`. A few dozen bytes in the loader at most
  (the `UP2OCR` read-and-test goes). Host test: a fake bus preloaded with
  the state T2 finds, enumeration must succeed; the mutant (old `enable`)
  must fail. Device proof: five soft resets in a row, the composite
  configured each time without the fallback, then one watchdog reboot.
- If T1 points at hypothesis 3 instead: Windows tears the old instance
  down once the last handle on its drive closes, so the fix is on the
  drive's side (how the loader lets Windows let go before it comes back);
  designed only after T1.

- Streaming CPU-written IN packets into both buffers without the OUT race
  (see above): would let command replies go back to back; low value now that
  bulk data goes by DMA.
- A short OUT packet by DMA (the end-of-receive signal): not needed while
  every DMA transfer is whole packets of a known length.

- GPIO14 polarity (cable present = high?) and whether the cradle and the cable
  behave the same: `rp-usb` shows the level live.
- Whether HaRET's "shutting down hardware" leaves the UDC enabled; RetroPane
  resets it either way (UDE off, then a fresh table).
- Whether the X51v routes the UDC through port 2 (`UP2OCR`): add `UP2OCR` to
  the probe if enumeration fails.

**Lead (2026-10-18): an ActiveSync session just before.** After the user
used ActiveSync (Windows Mobile Device Center) on the Windows 11 PC to
install a game, then went to the loader (through a watchdog reset and Dell's
restore screen), the loader reported and Windows registered nothing for the
Axim at all (no device, failed or otherwise, and no Plug and Play event),
through two re-docks. A soft reset in the cradle fixed it: the full
composite device (COM4 and the drive) at once. Likely: Windows kept the port
in the state ActiveSync's session left when the device vanished without
ending it. To test when it happens again: re-plug the cradle's cable on the
PC side instead of resetting, and look at the PC's USB port in Device
Manager before re-docking.

**Seen again, 2026-10-18 01:22-01:33, with Windows' side read** (no admin:
`Get-PnpDevice` arrival/removal times, the System log; the Axim docked on
hub 1 port 2 throughout):

| Time | What happened |
|---|---|
| 00:20:50-00:20:53 | "Device Descriptor Request Failed" (`VID_0000&PID_0002`) on port 2 for 3 s: the rp-clocks v3 run that never returned |
| 00:29:07 | Windows Mobile Device Center's two services (`RapiMgr`, `WcesComm`) **terminated unexpectedly** and restarted at 00:30:07 |
| 00:34-01:22 | `RapiMgr` event 8, "failed to connect due to communication (0x80072745)" (connection aborted) five times: ActiveSync sessions with the Axim in Windows Mobile, each ending badly |
| 01:19:25 | Windows Mobile's "Remote Adapter" (`413C:4011`) arrives |
| **01:22:55** | `413C:4011` **removed**, in the same second as a `RapiMgr`: the user started the loader and its start-up unplug worked (Windows saw the device leave) |
| 01:22:55-01:33:23 | **nothing**: no new device, no descriptor failure. The loader counted no bus reset in this time (`udc stats` afterwards: 2 resets in all, both from the re-dock), so its layout fallback, which waits for the PC to try, never fired |
| 01:33:23 | the user lifted and re-docked: the composite (COM4 + both drives) at once, 0 errors since |

So the unplug did reach Windows (the old device left), but **Windows never
enumerated the device that came back**, and nothing more happened until a
real unplug 10 minutes later. Every case so far has an ActiveSync session
(an RNDIS network link that Windows Mobile Device Center keeps open) cut by
the hand-over: Step B's five clean hand-overs had Windows Mobile's device
idle. Leading reading: the loader's SE0 is short (5 resets 30 ms apart,
~155 ms), so the PC's hub sees the "plug-in" while Windows is still tearing
down the old RNDIS device under a Device Center whose session was cut (its
services had already crashed once tonight). The port's new connection
arrives during that teardown and is dropped; the hub reports no further
change, so nothing retries it. A re-dock 10 minutes later is a fresh
change on an idle port. Not proven: that needs the USB trace (T1 above,
admin) across one hand-over made with Device Center connected.

**The gap in the loader, whatever the PC's reason.** The layout fallback
only acts when the PC *tries* (`resets != layout_resets`). A PC that goes
silent after the unplug leaves the loader waiting forever, and the user
re-docks. That is the class: the loader has no answer to.

**Proposed fix (the vote; not built).** It belongs in the shared driver
(`drivers/pxa-udc`), not in the loader alone: the development loader isn't in release
images (ROADMAP, ADR-0017) and the flash-booted OS has no hand-over from Windows Mobile,
but its USB service (LegacySync, the card drive) can meet the same silent PC (a PC waking
from sleep, a cut sync session). One rule in the driver, used by the loader now and the OS
later: not configured, **no bus reset for 10 s** since the last plug-in → unplug and
present again (the same SE0 the start uses, proven five times), then wait 20 s, 40 s, then
every 60 s. It never fires while the PC is talking or the device is configured, so a
working link is untouched; the cost is a counter and a time stamp (tens of bytes; the
loader's budget has room for this only with approval, as for any loader byte). It covers
this case if the PC takes a second plug-in once its teardown is done (what the re-dock
showed), and the 0-reset case after a watchdog reboot. Checks: an emulator host that
ignores the first plug-in (`emu-usb` variant) must get configured by the retry; the mutant
without the retry must fail; on the device, one hand-over with Device Center connected,
then the card install (go each). **Built and installed (2026-10-18, `pxa-udc`
`unplug::Patience`, card loader `c3ccdb4f`, 113,956 B; old boot files backed up in
`retropane-backups/2026-10-18/card-boot-before-silent-pc-retry-install/`).** Proven by
`reboot-wm` with ActiveSync connected (08:32:41 Windows Mobile's device arrived), then the
user started the loader: at 09:23:30 Windows removed `413C:4011` with the same `RapiMgr`
"connection aborted" as the failing night, and at 09:23:32 the composite was configured
(loader screen: configured yes, 2 resets, 36 setups, no "PC silent" line). So a cut
ActiveSync session doesn't always silence the PC; the failure is intermittent and didn't
recur here. The card loader starts and the retry does no harm; its rescue of a silent PC
is unproven until the case recurs (look for "PC silent: plugged in again" on the loader's
screen).

Alongside, cheaper still: start the loader from Windows Mobile only after
ending the ActiveSync connection (Device Center's disconnect, or the
cradle's cable out while it starts).

