# X51v Bluetooth (TI BRF6150) and USB host: what Windows Mobile shows

> Spec v0.1, 2026-10-18. Facts only, per [`../CLEANROOM.md`](../CLEANROOM.md).
> **Sources:** (D) the owner's A08 ROM (`local/imgfs-a08`, `local/xip-a08`):
> the registry (`default.hv`), Dell's Bluetooth drivers' names and strings,
> TI's chip set-up script; read for facts, no code. (M) Intel PXA27x
> Developer's Manual. (B) the Widcomm 1.7.1 package made to run on the
> X51v (R654, the owner's zip, kept in `local/re/bt-widcomm-1.7.1`): its
> `platform.reg` and install notes; settings only, read 2026-12-09.

## Bluetooth

| Fact | Confidence | Evidence |
|---|---|---|
| **The radio is a TI BRF6150** (single-chip Bluetooth **1.2**), ROM 2.12, **firmware 3.0.48** | confirmed (static) | (D) `TIInit_3_3_48.bts`: "BRF6150 2.12 ROM", "FW v3.0.48"; `BTHCI.dll` builds the file name `TIInit_%d_%d_%d.bts` from the chip's reported version |
| Bluetooth 1.2 means **no Low Energy, no Enhanced Data Rate, no Secure Simple Pairing**: every pairing on this radio is the old PIN pairing (E0 encryption) | confirmed (from the version; Bluetooth specification) | as above |
| It is wired to the PXA27x **BTUART**, used through Dell's `BTUartDMA.dll` (port `BTUart0`, DMA 6/7, SYSINTR 26) under Microsoft's stack (`BTHCI.dll`, the built-in transport, `COM5:`) | confirmed (static) | (D) registry `BuiltIn` transport → `BTHCI.dll`; `BTUart0` → `BTUartDMA.Dll`; interrupts.md |
| TI's script raises the link to **921,600 baud**; it also sets the radio's power tables, temperature thresholds and a voltage (VLDO) | confirmed (static) | (D) script comments |
| The script configures the chip's **PCM voice port** (clock as output, falling-edge polarity) and **"codec initial by I2C from BRF6150"** on its IO2/IO3 pins as SCL/SDA. So the radio may talk to an audio codec over I2C itself, and carry call audio over PCM | likely (TI's script; the board's wiring unknown) | (D) script comments |
| The audio driver's I2C lock `CI2C_Mutex_H` is shared with **another driver** (docs/hw/audio.md); the BRF6150's own I2C to a codec would be such a user | guess (fits; unproven) | audio.md, the script |
| `BTControl.dll` touches no hardware (its `BTC_PowerUp`/`BTC_PowerDown` are empty; it reads the registry, waits on an event and calls `BTHUTIL.dll` ordinal 1): **the radio's power and reset are in `BTuartDMA.dll`** | confirmed (code) | (D) static read, 2026-10-18 (ADR-0033 P-S0) |
| **Bluetooth is told whether Wi-Fi is on, by TI's vendor command `0xFE15`** (not in TI's script; Dell's `BTHCI.dll` sends it, `FUN_021d6b78`): 18 parameter bytes, `[wifi_on, 0xE9, 0x01, 0xFF x11, m, m, 0xFF, m]` with `m` = `0x00` while Wi-Fi is on and `0xFF` while it is off. A thread (`FUN_021d7770`) sends it each time the OAL signals a radio change, from `0xAC00142D` bit 0 (Wi-Fi powered); `HCI_OpenConnection` takes the same path with Wi-Fi on. The bytes' meanings are not named in anything read (TI's coexistence parameters; the `0xFF`s read as "unchanged" or "all"); the Wi-Fi side is in [acx100.md](acx100.md) "Sharing the air with Bluetooth" | confirmed (static) | (D) BTHCI.dll, decompiled 2026-12-09 |
| **The radio uses TI's sleep protocol (HCILL)**: `BTHCI.dll`'s receive loop (`0x021D666C`) takes the single bytes `0x30`-`0x33` as packets beside H4's types 2-4: `0x30` (the radio going to sleep) answered `0x31` while awake (`0x021D65CC`), `0x31` taken (`0x021D663C`), `0x32` (the radio waking) answered `0x33` while asleep, or taken as the answer when the host had sent its own `0x32` (`0x021D651C`), `0x33` taken (`0x021D6598`); with a packet to send while asleep the host sends `0x32` first and sends the packet once the link is awake (its state at `+0x3C`: 0 asleep, 1 the host waking it, 3 awake). TI's script has no `0xFD0C` (later chips' sleep set-up), so the BRF6150's ROM or one of the script's `0xFE`/`0xFF` vendor commands turns it on | confirmed (static) | (D) BTHCI.dll, decompiled 2026-12-09 (`local/re/ghidra-c/imgfs-a08_BTHCI.dll`) |
| `BTHCI.dll`'s `WakeUpTimer` and `ResetDelay` registry values: a wake wait and a reset wait (their use not yet read) | guess | (D) strings |
| Profiles in Dell's ROM: A2DP stereo (`bta2dp.dll`), headset/hands-free audio gateway (`bthasplugin.dll`), HID keyboards and mice (`bthhid.dll`, `bthidsvc.dll`, `kbdhid.dll`), phone book (`bthpbap.dll`), serial ports | confirmed (files) | (D) |

### On the X51v (2026-12-09, kit os-0014, `rp-btstart`, card logs btstart-0001 to -0009)

- **As Windows Mobile leaves it** (Bluetooth on): the power bits and the
  reset bit set, GPIO42-45 in their BTUART functions, the 32 kHz clock on
  (`OSCC` `0x0F`, GPIO10 function 1), the radio's CTS asserted; yet it
  answered **nothing at any speed** (HCI Reset at 115,200 and 921,600, awake
  and woken by HCILL, with and without flow control: not one byte back).
  **Confirmed (device).** So the host must not rely on the radio's state at
  hand-over.
- **Its own reset fixes it:** CPLD `0x18` bit 0 cleared 10 ms then set,
  300 ms (Dell's wait): HCI Reset answered at 115,200 at once; HCI 2, LMP 2,
  maker 13 (TI), subversion `0x0DB0`, which names `TIInit_3_3_48.bts`.
  Confirms `0x18` bit 0 as the reset, active low. **Confirmed (device).**
- **The first command after the script's speed change is lost:** after
  `0xFF36`'s answer both sides move to 921,600, and the next command
  (`0xFE37`, the VLDO voltage; with it left out, `0xFF01`) is answered by
  **HCI Hardware Error, code `0x06`**, never its Command Complete; the same
  command alone at 115,200 is answered (status 0), and commands sent later at
  921,600 are answered. **Confirmed (device).** `rp-drv-brf6150` now lets
  the line settle after a speed change (50 ms with nothing heard, a fault
  report passed over) and sends a command once more when a Hardware Error
  comes while it waits (Dell's `BTHCI.dll` has a `ResetDelay` value, likely
  for the same wait).
- **Then the whole script:** 47 commands answered as it waits in 241 ms;
  the radio's address read (a TI block, `00:12:D2`); an inquiry found three
  devices in 6.3 s, names and signal read, the first at 391 ms; the link
  stayed awake when idle for 400 ms. **Confirmed (device).**

### The radio's power-up and power-down (static, `BTuartDMA.dll` `0x023C234C`, facts only)

Three small functions switch one CPLD bit each through Windows Mobile's
shared shadow (the same 10-way helpers as the other drivers: one sets, one
clears); the waits are busy loops on the OS timer.

**Power-up, in order:**

1. `CKEN` bit 7 on (the BTUART's clock).
2. GPIO42 and GPIO44 made inputs; 300 µs.
3. **CPLD `0x16` bit 3 set** (the radio's power, stage 1); 5 ms.
4. `OSCC` bits 1 and 2 set (the 32.768 kHz oscillator on and its output
   enabled), **GPIO10 made an output, function 1**: the PXA's 32 kHz clock
   output, most likely the radio's slow (sleep) clock.
5. **CPLD `0x10` bit 2 set** (power, stage 2); 300 µs.
6. GPIO42-45 to the BTUART's functions: 42 RXD (function 1), 43 TXD (2),
   44 CTS (1), 45 RTS (2); 300 µs.
7. **CPLD `0x18` bit 0 set: the radio out of reset** (the bit is the
   reset line, active low); 300 ms before the port is used. The radio needs less: up whole
   with 90, 100, 120 and 150 ms, twice each (night-radios-rp-radios-4,
   2026-12-25); ours waits 150.

**Power-down:** `0x18` bit 0 cleared (reset held); 300 µs; `0x10` bit 2
cleared; 300 µs; GPIO42-45 back to plain GPIOs driven low; 300 µs; `0x16`
bit 3 cleared; 50 ms; GPIO42 and 44 made outputs (low). The 32 kHz output
and the BTUART clock are left as they were.

**The blue light (R738, `0x023C56B4`, the routine's last call, facts only):**
after either sequence the routine drives **GPIO22**, an output. Power-up:
high, 1 ms, low, 550 µs, high (an enable pulse to the light's driver);
power-down: low. The light is not the OAL's notification light (CPLD `0x10`
bits 8-15 and `0x1A` bit 3 were already clear in kit os-0025's log while it
shone); it follows GPIO22, which Windows Mobile leaves high, and which ours
never drove until R738, so the light shone with both radios off. Ours now
does both steps in `power_up` and `power_down`.

| Fact | Confidence | Evidence |
|---|---|---|
| CPLD `0x16` bit 3 and `0x10` bit 2: the radio's two power stages; `0x18` bit 0: its reset (clear = held in reset) | likely (code; the roles from the order) | (D) `0x023C6F94`, `0x023C6FC0`, `0x023C6FEC` and their calls |
| GPIO10 (function 1, with `OSCC` TOUT_EN) feeds the radio a 32.768 kHz clock | likely (code; the PXA27x manual's GPIO10 output function) | (D), (M) |
| The BTUART on GPIO42-45 with hardware flow control (CTS, RTS) | confirmed (code) | (D) |

### TI's set-up script, read whole (2026-12-08)

`TIInit_3_3_48.bts` (9,177 bytes, the same in ROMs A08, L11 and L16)
parses whole by TI's published BTS layout: the magic `BTSB`, a version
word (1), 24 bytes to the first action, then actions of a 16-bit type and
a 16-bit length each: 47 HCI commands (type 1; 30 of them the vendor
command `0xFF05`, the rest `0xFF88` x3, `0xFE30` x3, `0xFF01` x2 and one
each of `0xFF36`, `0xFE37`, `0xFE21`, `0xFF61`, `0xFF83`, `0xFF90`,
`0xFE38`, `0xFE08` and the standard `0x0C26`), 47 waits for the chip's
answer (type 2), one serial change (type 3: 921,600 baud, flow control
on) and 52 comments. **Confirmed (the file).** So our host runs the
user's own copy as it is: the script checked whole before a byte goes to
the chip (its lengths must end at the file's end), each command sent and
its answer waited for, the port raised when the script says.

**Each record's layout** (read 2026-12-08): a command is a whole H4
packet (`01`, opcode, length, parameters); a wait is a timeout in ms
(5000), the answer's length, then the exact H4 event expected (Command
Complete naming the command, status 0); the serial record is the baud
then flow control. The script's first command, TI's vendor `0xFF36`,
sets the radio to 921,600 before the port follows. **One finding:** the
waits expect Command Complete's command credit (the count of commands
the radio will take next, HCI's flow control) as 0 where a radio may
send 1; `drivers/brf6150` compares every byte but that credit, so a good
set-up is never failed by it. **Built:** `rp-drv-brf6150` (the script
checked whole, run answer by answer, H4 framed in any split, TI's
script-name numbers); 9 tests, TI's own script run whole against a model
radio when the owner's ROM dump is on the PC.

### What Widcomm's port to the X51v sets (2026-12-09, R654, static)

A second stack that ran on this hardware, read for its settings (the
paired devices and keys in the file are its author's, left out). It
replaces Microsoft's stack above the same radio and port, so what it
agrees on is checked twice and what it adds is a lead:

| Fact | Status | Source |
|---|---|---|
| The same port: `COM5`, opened at 115,200 baud, 8 bits, no parity, one stop bit, **hardware flow control** (TI's script then raises it, as under Microsoft's stack) | confirmed (static, twice) | (B) `SerialTransport`: Port 5, BaudRate 0x1C200, FlowControl 1; (D) above |
| The radio set up by **TI's scripts through `TIBinaryParser.dll`** (the same `.bts` format), with a post-set-up script `\windows\TIPostInit.bts` | confirmed (static) | (B) `RadioInitLibrary`, `RadioInitPostLoadScript`; the post-set-up script is in neither the zip nor Dell's A08, L11 or L16 ROM, so Widcomm runs without it |
| **Wi-Fi coexistence by script**: `TICoexEnable.bts` and `TICoexDisable.bts` named, the feature off (`BtWLANCoexistance` 0) | lead (static) | (B) `RadioWLANCoexEnableScript`; neither script is in the zip or the ROMs; Dell's `BTHCI.dll` sends `0xFE15` instead (above) |
| **AFH on** (adaptive frequency hopping, Bluetooth 1.2: hops around the Wi-Fi channel) | lead (static) | (B) `EnableAFH` 1. Ours: AFH's channel map from the channel `rp-wifinet` joined (`HCI_Set_AFH_Host_Channel_Classification`), on top of `0xFE15`, a measurement for the Bluetooth work |
| Power: `PowerOffState` 3, `KeepPowerOnMask` 0x20000000, idle sleep after 3 (`MaxIdleSleep`) | names only (static; units unknown) | (B) `PowerMode`, `MaxIdleSleep` |
| Up to 7 links at once (`MaxSimultConnections`) | confirmed (static; Bluetooth's limit for one piconet) | (B) |
| Widcomm's own speed change, when `ShiftSpeed` and `ShiftCommand` are set (they aren't here: TI's script does it): wait 2 s (100 x 20 ms), write the command, wait 200 ms, then move the port, **never reading the radio's answer** | confirmed (static) | (B) `BTCeStack.dll` `0x110280` (REA, Ghidra 12.1.4). Ours moves the port on `0xFF36`'s answer (`rp-drv-brf6150`, proven on the X51v): no fixed wait, and a radio that refused is seen, not talked past |

### The port's history, from its own thread (2026-12-09, R654, claims)

The MobilitySite thread "Widcomm for Axim x50v and x51v" (85 pages,
2006-2007; its first post kept as the project's state, read through the
Internet Archive's 2010-10-27 copy). Claims by its users, not measured by
us; each is a thing to check on the X51v:

| Claim | Status | Use for us |
|---|---|---|
| Two bases: Widcomm 1.5.200 and 1.7.100; the owner's zip is the early 0.03 (1.7.1). The last package, 0.5 (2006-06), added A2DP, HFP/HSP, coexistence and the faster link | claim | 0.5's files are the better reference if they can be found (their hosts are gone) |
| At 115,200 baud A2DP was impossible; the speed raised later (to TI's 921,600) | claim; matches the script (above) | our link already runs at 921,600 |
| **A2DP hung at random at 921,600 with hardware flow control**; their fixes: 460,800 baud, or flow control off at 921,600 | claim (a workaround, cause never found) | **P-S4's first check**: a sustained stream at 921,600 with flow control on, counting overruns and stalls. Rule 0: find the cause (the BTUART's automatic RTS/CTS, its FIFO trigger levels, DMA burst against RTS) rather than drop speed or run without flow control, which risks lost bytes |
| Bluetooth and Wi-Fi together needed a coexistence patch (later folded in) | claim | the `0xFE15` command and AFH's channel map (above) |
| HFP/HSP needed the question answered whether call audio goes to the radio's PCM port directly or through an SCO driver | open (also our PCM question, ADR-0033 P-S0) | P-S5 |
| Working on 0.3: DUN, PAN, OBEX, ActiveSync, serial, keyboard; audio not | claim | HID keyboards ran on this radio under Widcomm |

### The v0.5 package read against Dell's (2026-12-09, R654; REA and a script diff, static)

The package itself (`BroadcomBluetoothStackX51V05.zip`, 3.3 MB, the thread's last release),
`BTSpeedSwitcher.zip` and Menneisyys' `FlowControlHack.reg` were fetched through the
Internet Archive (the hosts are long gone); the two separate patches (`Coexistance3.zip`,
`hfphsp.zip`) were not archived, but 0.38 folded both in. Kept under `local/re/bt-widcomm-0.5/`.

| Finding | Status | Source |
|---|---|---|
| **v0.5 does not use the X51v's WM5 radio script; it uses Dell's own Widcomm-era one** (see the A04 section below: Dell's X50v WM2003SE ROM ships this same "HTC_P10.3" script; HTC built the Axims). It ships `MkSpk100.bts` ("HTC_P10.3", 2005-02, the same BRF6150 2.12 ROM) where Dell's ROM has TI's `TIInit_3_3_48.bts` ("P3.12", 2005-04). Same 47-ish commands, but 14 of the ROM patch writes (`0xFF05`, TI's firmware fixes in the radio's RAM) differ: a different, earlier patch set | confirmed (both scripts listed with `bts.py`, diffed) | (D) and the package |
| **The script drives a call codec**: six `0xFE0E` writes over the radio's I2C pins to a TI TLV320AIC1110 voice codec (address `0x71`). Dell's WM5 script sends none, but Dell's WM2003SE ROM sends the same writes (below), so the codec is on the X50v's board; the X51v WM5 script still opens the radio's I2C pins (`0xFF01 22F0FEFF2200`), a sign it is there too | confirmed (scripts); on the X51v likely, a device read settles it | as above, and Dell's A04 |
| HTC's script never raises the baud rate; Widcomm sends `0xFF36` itself from the registry (`ShiftCommand` = `36 FF 04 00 10 0E 00`, 921,600; `ShiftSpeed`). **BTSpeedSwitcher only rewrites those two values** to 460,800; the FlowControl fix sets `FlowControl=0` | confirmed (registry in the CAB, the tool's strings, the .reg) | the package |
| Extra in HTC's: `0xFE02 01` "change to long buffers" then `HCI_Read_Buffer_Size` ("specific demand from Widcomm"); `0xFF1D` "power level 7"; `0xFE24 01 01` (unknown); `0xFE15` sent once, fixed "Wi-Fi on" | confirmed (script) | as above |
| Dell sends `0xFE15` live, on/off as Wi-Fi changes (above), where HTC's script pins it on | confirmed | (D) `BTHCI.dll` and the script |
| **Call audio routing**: v0.5's `MkSpk_PCM_Routing.dll` (`SetAudioRouting(on)`) opens `WAV1:` and sends Dell's audio driver its private request `0x1D000C` with sub-codes `0x75` and `0x74`. In Dell's `wavedev.dll` (A08) `0x75` calls the codec object's method at vtable `+0x34` (both on and off take the same path) and `0x74` returns 8, not supported. So the X51v's call audio goes radio PCM → the WM8750 via Dell's audio driver, switched by that one method | confirmed (code, both sides) | REA: `MkSpk_PCM_Routing` `0x101008`; `wavedev` `0x2460c58`, `0x2463ea4` |
| **What that method writes** (read 2026-12-09): the audio object's `+0x34` (`0x2465240`, the class with vtable `0x2460800`) takes one word, input route in the high half (bits `0x13`), output route in the low (bits `0x3D`), and rewrites the WM8750's **analog** routing: power (R25, R26), inputs (R32/R33), the output mixers (R34-R39), R23 and R24; the digital interface stays I2S from the processor (R7 = 2, R8 = `0x20`) every time. **Nothing switches a digital PCM path from the radio into the WM8750** (it has one interface, and the processor holds it). So either the radio's PCM port reaches the board some other way (an analog path the route selects, or not wired at all), or call audio was never right under Widcomm (the thread says HFP/HSP worked "in some cases") | confirmed (code); the wiring is unknown | REA: `wavedev` `0x2465240`, `0x24651a8`, `0x2465428`, `0x24656d4` |
| v0.5's defaults: the serial port service with **authentication and encryption off**, discoverable | confirmed (registry) | the package |
| `brcmradioinit.dll` is Broadcom-radio code (mini-driver download, BD_ADDR write), unused on the TI radio | confirmed (strings) | the package |

A late user report on v0.5 (page 84, 2008, an X51v on WM6.1 A08): a headset, GPS and TomTom worked at once, but a headset carried a low steady noise and **a quiet click every 20-30 seconds**. A check for P-S5: a periodic event on that period (the radio's temperature recalibration, which TI's script tunes, a sniff or power-table change, or a channel-map update) audible in an SCO stream; our call path must log every such event against the click.

### Dell's own Widcomm: the X50v's WM2003SE A04 ROM (2026-12-09, R654, R666; static)

Dell's `R101809.EXE` (24.86 MB, dl.dell.com, the X50v VGA WM2003SE A04 update, 2005-06-29) holds `AximX50v_A04EN.IMG`: XORed with a 64-byte key and 15 flat XIP regions with ROM-compressed (LZX) files. `romdump flat` now reads it (`tools/romdump`: `dellimg`, `cecompr`); all 767 items extract. Kept under `local/re/bt-dell-x50v-a04/`.

| Finding | Status | Source |
|---|---|---|
| The stack is **Widcomm BT-PPC 1.5.0 build 2600** (v0.5: 1.7.1 build 3400) | confirmed (version strings; the two `BtCeStack.dll`s share about half their code (397 of ~805 decompiled functions identical once addresses are masked, many at the same offsets), so v0.5's core is Dell's grown, not a different stack | confirmed (version strings; REA, both decompiled) | `BtCeStack.dll` both |
| **Dell's radio script is HTC's "HTC_P10.3"** (`TIPostInit.bts`): the same patch writes as v0.5's `MkSpk100.bts`. v0.5 added `0xFE02 01` (long buffers), `HCI_Read_Buffer_Size`, coexistence and the codec start into one file; Dell's sends `HCI_Read_BD_ADDR` instead and keeps those apart | confirmed (both listed, diffed) | `TIPostInit.bts` |
| Dell switches **coexistence live** by two scripts, `TICoexEnable.bts` / `TICoexDisable.bts` (`0xFE15` first byte 1/0; TI's "Soft Gemini", 2004-06-13), and **call audio live** by `BTVoiceEnable.bts` / `BTVoiceDisable.bts` (the TLV320AIC1110's power-up and power-down over the radio's I2C) | confirmed (scripts, registry `RadioWLANCoex*Script`, `BTVoice*Script`) | A04 |
| **Dell's Widcomm ran the link at 460,800 baud with flow control on** (`SerialTransport`: `BaudRate` = 460800, `FlowControl` = 1, COM5, 8 bits); the WM5 Microsoft stack runs 921,600 (TI's script). v0.5's "A2DP fix" of 460,800 was Dell's own setting | confirmed (registry values) | `default.fdf` |
| Dell's other choices: `EnableAFH` = 1, `LowPowerSupport` = 1, `MaxSimultConnections` = 7, `PowerOffState` = 3, `InactivityHandling` = -1; **security tighter than v0.5's**: `AllowOthersToDiscover` = 0, `WhoAllowedToConnect` = 2, `SecurityType` = 2 | confirmed (registry) | `default.fdf` |
| **Call audio on Dell's board, put together**: radio PCM → the TLV320AIC1110 (powered per call) → analog → the WM8750's analog inputs and mixers, which Dell's `wavedev` request `0x1D000C`/`0x75` routes (above). An analog path, which fits the hiss and periodic click a v0.5 user heard | likely (scripts + code agree; not measured) | above |

**Rule 0, what we take** (Claude's call, the owner's delegation 2026-11-30):

- *Theirs (v0.5):* Dell's own Widcomm-era script with coexistence pinned on and the codec started at boot, the older radio patch, the speed fixed in the registry and lowered or run without flow control when A2DP hung, security looser than Dell's.
- *Dell's:* Widcomm 1.5 at 460,800 with flow control, coexistence and the call codec switched live by scripts, AFH on, hidden and paired-only; on WM5, Microsoft's stack at 921,600 with TI's newer patches and coexistence from a polling thread.
- *Ours:*
  1. **TI's P3.12 patch set** (Dell's WM5 file, the newest for this ROM), with the voice codec's start and stop sent per call as Dell's Widcomm did, and coexistence sent live. The HTC_P10.3 set (Dell's Widcomm and v0.5) stays a fallback, compared only if P3.12 shows a fault.
  2. **Coexistence from the Wi-Fi service's own state** (we know the radio's power exactly, no polling): `0xFE15` on every Wi-Fi on/off, and when a Wi-Fi channel is known, AFH's channel map (`HCI_Set_AFH_Host_Channel_Classification`) marks that channel's 22 MHz bad. Both vendors use only the first.
  3. **Long buffers tried and measured**: `0xFE02 01`, then `HCI_Read_Buffer_Size` before and after. Keep it if the ACL buffers grow and A2DP's throughput rises (P-S4).
  4. **Transmit power per link from RSSI** (`HCI_Read_RSSI`; TI's power-table commands) instead of HTC's fixed level 7: range when needed, battery the rest of the time (R659).
  5. **921,600 baud with flow control kept on** (Dell's Widcomm chose 460,800, its WM5 stack 921,600). The A2DP hang goes to P-S4's first check: count overruns and stalls in a long stream and find the cause in our BTUART/DMA driver. Neither of their workarounds (half the speed, or no flow control) is acceptable.
  6. **Call audio: both paths built, measured, the better kept.** Dell's is analog (radio PCM → TLV320AIC1110 → WM8750). Ours by default is digital: the BRF6150 carries SCO voice as HCI packets (`HCI_Write_Voice_Setting`; TI's `0xFE08` picks the voice path), and at 921,600 baud a 64 kbit/s call is under 10% of the link. Our audio service mixes it like any other stream. This needs no answer to the wiring question, works whatever the board did, and lets us use our own echo cancelling and the speaker/headset choice in software. Dell's analog path is the comparison (one run each: noise floor, the 20-30 s click, battery draw); it wins only if it measures better (P-S5).
  7. **Security at least Dell's**: hidden unless pairing, paired devices only, PIN pairing on links we start or the owner allows; R11's profile list. The serial port is never offered on the built-in radio.

### Keyboards, controllers and headsets: the images (2026-12-09, P-S3 and P-S4; emulator only)

Two loader images on one shared host (`rp-bt-x51v`: the radio set up as
`rp-btstart` proved it, then `host`: the ACL buffers counted, a device
found by its class, paged and paired, the link authenticated and
encrypted before any channel, L2CAP answered, frames sent in the radio's
pieces and put back together):

- **`rp-bthid` (P-S3, 11 steps).** A keyboard (class major 5, minor bits
  01 or 11) or a game controller (major 5, minor 0001 joystick or 0010
  gamepad: a PS4 controller says `0x002508`), the nearest first. A
  keyboard pairs with a fresh 16-digit PIN from ADR-0029's generator,
  typed on it (Windows Mobile and Widcomm: a PIN the user makes up, often
  4 digits); a controller and a headset have no keys and answer with
  their fixed "0000", as on every host, and their link is still
  encrypted (Windows Mobile never asked that of a HID device). ADR-0033
  P3's notice shows before every pairing. A keyboard is switched to the
  boot protocol, which every keyboard must speak, so any keyboard types; a
  controller's layout is read from its own SDP record into `rp-hid`
  instead of a table of known controllers, its raw report shown beside
  it so a layout `rp-hid` can't read still says what it sends. Step 11
  measures the outgoing stream headphones need with L2CAP's echo (every
  device must answer it): the largest size the device answers (600, 300
  or 44 bytes), three in flight, 5 seconds, against A2DP's ~345 kbps, so
  the half of the sound path a controller can exercise is measured on the
  X51v before any headset run. Claude's call (the owner's delegation
  2026-11-30): a game controller is HID input, P3-A's "keyboards, mice".
- **`rp-bta2dp` (P-S4, 11 steps).** A headset (class major 4 with a
  headset, hands-free, speaker, headphones, portable, car or hi-fi minor
  class), paired with "0000", its AudioSink record read for AVDTP's PSM
  (0x0019 only), SBC agreed over AVDTP as a bitpool range (`rp_bt::avdtp`),
  the media channel opened and a chime (C, E, G, high C, each fading over
  half a second) streamed for 10 seconds at 5% of full scale, the
  owner's test level. Reported: packets, rate, the bitpool's range as the
  radio's queue steered it, the encoder's and the sending's share of the
  processor (ADR-0033 R5's cost question, R636), and how far behind real
  time it fell.
- **`rp-btpower` (R667, 8 steps).** What the OS needs to use Bluetooth
  with no Windows Mobile to switch it on: the radio powered up from off
  by Dell's sequence above (never run by our code before: watched, board
  bits), set up by TI's script and its address read, powered down by
  Dell's sequence and checked silent (no answer to HCI Reset), then up
  once more so a second power-up is shown too; left as found.
  `bring_up_on` takes the board's parts from its caller (the OS owns
  them) and powers the radio up itself when asked (`Power::Up`); the
  test images keep `Power::AsFound`.
  **Passed on the X51v 2026-12-10 (btpower-0001, R670 run 4):** found
  off; Dell's sequence powered it up, its CTS ready **89 ms** after the
  reset's release (Dell waits 300); HCI 2, LMP 2, maker 13 (TI),
  subversion 0x0DB0; TI's script (9,177 B, 95 actions) answered in
  241 ms, up and set up in 713 ms; its address read (kept in the run log); powered
  down, silent to HCI Reset; up again (89 ms) and answered; left off as
  found. The first time our code powered the radio.

**The PS4 controller, passed on the X51v 2026-12-10 (R670 run 1; bthid-0003
to -0007, the owner: "worked well").** Found by its name ("Wireless
Controller", -54 dBm), paired with PIN 0000 (legacy), authenticated and
encrypted, its 356-byte report descriptor read (`rp-hid` now skips the
77-byte and longer vendor reports instead of refusing the descriptor), the
bond sealed on the card. Asked for feature report 2, it switches to its
full report 0x11 (78 bytes): the basic part read by its own descriptor
(14 buttons, the hat as the D-pad, X/Y and Z/Rz sticks, Rx/Ry triggers),
the touchpad's two fingers (12-bit x and y, from byte 37) and the battery
(byte 32) by Sony's layout. Run -0007: every button, direction, stick,
trigger and both fingers, 8,557 reports in 56 s, nothing dropped. The
outgoing-stream echo measured 61-66 kbps out with answers sharing the line.

**Music to the Astro A50, heard on the X51v 2026-12-10 (R670 run 2;
bta2dp-0005, the owner: "i heard the rising notes").** Found by name, paired,
the A50 looked this host up twice (SDP, its MTU 48) and our one-record SDP
server answered (25 and 10 bytes); SBC agreed at 44.1 kHz joint stereo, 16
blocks, 8 subbands, loudness, bitpool 2-53. Ten seconds played: 440,960
samples in 403 packets, 277 kbps, the bitpool adapting between 41 and 53,
the encoder taking 6.2% of the processor, at most 101 ms behind. Whether it
sounded clean: the owner, "sounded fine".

**What the A50's link carries, and how the music fits it (R670 runs
bta2dp-0006 to -0022, 2026-12-10).** Until 24aa4bea no music packet
reached the A50 at all: the host's ACL piece buffer was 300 bytes, under
the BRF6150's 339-byte pieces (Read Buffer Size: 339 bytes, 6 buffers), and
every L2CAP frame past 295 bytes was dropped unsent. Fixed, the link to
the A50 delivered 198-231 kbps however it was asked (link quality 235-255,
AFH on, every packet type up to DH5 allowed): a third of what basic-rate
DH5 carries on other hardware (630-700 kbps). The likeliest reading, not
proven: the A50 time-shares its radio with its own base station, and a
phone reaches it on EDR (2-3 Mb/s), where the same share carries 2-3 times
more. Windows Mobile on this X51v plays music to the same headset
cleanly, and was choppy only while a demanding game ran (the owner,
2026-12-10, correcting an earlier note that left the game out): Dell's
stack carries clean music over this link, the bar ours must meet. A fixed bitpool does not fit that link: 53 (328 kbps)
stalls and gaps, 13 plays thin. **Ours (rule 0): `rp_bt::a2dp::Rate`**,
rate control in BBR's way rather than SBC's usual fixed or
lag-stepped bitpool: every 500 ms it takes the bytes the radio reported
sent (each piece's size kept until its Number Of Completed Packets), keeps
the best of the last four windows as the link's rate, sends 85% of it,
probes 15% higher every 3 s (30% after a probe that held, and only halfway
to a level that failed in the last 8 s), steps down to what the last window
delivered when sends waited on the radio over 40% of it, and brakes to 75%
of it when the music falls 80 ms behind (past 300 ms it skips to real time).
Checked on the PC against a simulated radio (`a2dp_rate_sim`: 6 buffers of
339 bytes, a headset holding 200 ms): no gap at 150, 220 or 700 kbps, a
link that falls from 300 to 150 kbps and back, one sharing its time in 12
ms of every 30, and one wandering between 160 and 280 kbps every 200 ms;
settled bitpools 24-36 at 220 kbps, 53 at 700. The encoder lab (local,
the owner's song against its source): SBC tricks were worth about 1 dB of
noise-to-mask, the link's rate many times that; 32 kHz scored worse;
our encoder beat ffmpeg's at the same rate.

**Run 24 (bta2dp-0024, 2026-12-10 evening): paired, played, and the
quality sank for this side's own pauses.** With the page retry and the
fixed PINs in, the A50 paired on the first page, encrypted, agreed SBC
(bitpool 2-53), opened AVRCP (it keeps its own volume) and played all six
pieces to the end; signal ideal, link quality 235-255. But the bitpool
fell from 33 to 25 and 12 in the set-up's first two seconds, to 2 at the
song's start (4.01 s) and again at 8.10 s, crept back only to 11 by 23 s:
the owner heard the song "very far away, very low quality, ... muffled".
The radio was never the limit: in every song piece it waited 0% for a
buffer and delivered all it was given. The packet trace off the card
(`sent.bin`, each packet's media time and bitpool) put every cut at a
piece's start, where the image reads the radio's signal and link quality
and writes its log lines to the card (up to 137 ms a write): the stream
paused, the radio drained and idled, then the catch-up filled it. The
window holding the pause measured "delivered" over the whole half second,
idle time included, and `Rate` fitted the quality to that. **Fixed (rule 0,
BBR's own rules, which the first version left out):** the link's rate is
the bytes delivered over the time the radio had pieces to send (the host's
`busy_us`: from a piece handed to an empty radio to the report that
empties it), so an idle radio never reads as a slow link; and a window in
which no send waited for the radio is app-limited: its sample may raise
the estimate, never lower it, its lag is caught up rather than cut, and a
probe in it is not judged failed. `a2dp_rate_sim` now checks the window as
the image does (when the sender wakes, before it catches up) and pauses
the sender 300 ms at every piece: before the fix it reproduced the run
(53 cut to 40 at every pause on a free link, 22 to 7 on a busy one); after
it, no cut on a free link and the busy link's level kept, the six earlier
cases unchanged. Why ours beats the usual: Bluedroid and PulseAudio cut the
bitpool on any long queue or late send, the same false reading; ours tells
this side's pauses from the link's by the radio's own buffer waits.

**Run 25 (bta2dp-0025, 2026-12-10 evening): much better, but tinny at the
start and one cut-out.** Paired first try, all six pieces; the song held
bitpool 7-27 (run 24: 2-8). The owner: "much better in some parts, it did
cut out in the middle of the song and started out sounding tinny ...
started sounding better at the end". The log: the chime's piece waited 33%
for a buffer (the set-up's AVRCP and SDP sharing the radio), the first song
piece sat at 7-18 and the climb back took 8 s (probes every 3 s); the third
song piece waited 25% (longest 55 ms, link quality once 0) and fell 241 ms
behind, past the headset's 200 ms. **Fixed, each case first reproduced in
`a2dp_rate_sim` and each window's reason traced (`Rate::why`,
`RP_RATE_TRACE=1`):** an idle radio (sends waited under 5%, the stream
caught up) climbs every half second at +15% rather than on the 3 s clock;
a probe holds only if the radio delivered its rate (a probe that used up
the 100 ms head start was judged held, the next window 165 ms behind); a
failed probe returns to the level it climbed from, not under it; a busy
window just past the link's edge steps to 95% of what was delivered, not
the full 85% headroom; sends waiting count as a slow link only when the
radio delivered less than the stream needs (a catch-up waits too); and a
lag brakes only when the link's surplus can't repay it within 1 s, then
just enough to repay it (a 130 ms lag at the edge an 11% cut, not a fixed
25%). The simulator also stopped lending an idle radio saved air time (it
read 450 kbps on a 220 kbps link). Nine cases now pass with no gap and no
window more than 4 under the level before it (`steady`): run 25's link
reaches 26 by 4 s and holds 23-27, the 180 kbps link's level. The image
also holds the card log while music plays (`cardsink::hold`, as Wi-Fi's
image does: the 137 ms sector writes were the pauses) and lists every
quality change with its reason after the music.

**Run 26 (bta2dp-0026, 2026-12-10 evening): worse; "muffled and cutting
out, ... even the beeps sounded much worse".** The quality list showed the
cause: at every piece's start (4.3, 8.2, 12.2, 20.2 s) the stream fell
behind (up to 346 ms; 345 ms skipped) with the radio waiting 0%, and the
lag brake cut to bitpool 5-9. Holding the card log had not removed the
pause: the image still printed 3-4 lines there, each scrolling the screen
(about 148 ms a line, R652's measure in Wi-Fi's image). And while this
side stalled it read none of the radio's sent-piece reports, so `busy_us`
ran on through the stall and the link read as slow: the simulator, which
read reports at once, could not see it. The chime: a timed probe at 0.5 s
took it to 38 during the set-up, sends waiting 51%. **Fixed, run 26 first
reproduced in `a2dp_rate_sim` (reports read only while the host is free,
no pieces handed over during a stall; 15 at every stall before):** a
window the sender itself stalled in (a gap over `HOST_STALL_MS`, 20 ms,
between passes of its loop) takes no decision; every line printed while
music plays is kept in memory and shown when it ends (`Held`, as Wi-Fi's
image keeps its lines), and the image logs its longest stall; the stream
starts at 26 (under the A50's worst measured link) with no timed probe in
its first 3 s; and it never falls under the A2DP specification's
low-quality level, bitpool 19 (`FLOOR_BITPOOL`), unless the lag reaches
200 ms (`DANGER_MS`). Ten simulated links pass with no gap and no sag; run
26's holds 26-30.

**What the industry does, researched (2026-12-10 evening, the owner: "i
asked you to research all of this"; "do they start out sounding terrible
and then get better?").** They don't. Android's source (`system/bt`,
android12-release: `stack/a2dp/a2dp_sbc_encoder.cc`, `a2dp_sbc.cc`,
`btif/src/btif_a2dp_source.cc`): the SBC rate is set once when the stream
starts, 328 kbps (`A2DP_SBC_DEFAULT_BITRATE`, bitpool 53) to an EDR
headset and 229 kbps (`A2DP_SBC_NON_EDR_MAX_RATE`) to a basic-rate one,
and never changed while it plays; no congestion or link-quality path
touches the bitpool; the encoder runs every 20 ms
(`A2DP_SBC_ENCODER_INTERVAL_MS`), and a send queue past its limit is
dropped whole and counted (`tx_queue_dropouts`). PulseAudio and PipeWire
start at the agreed maximum and step down a fixed amount only when the
socket backs up (mailing-list patches and a project mirroring PipeWire's
`a2dp-codec-sbc.c`; PipeWire's own GitLab refused automated reads). Not
found: TI's documentation of the Bluetooth side of its Wi-Fi coexistence
("Soft Gemini"; Linux's wl12xx driver has its Wi-Fi side: modes off,
protective, opportunistic, and how long Wi-Fi may hold the shared antenna
during Bluetooth traffic), the chip's default for it, and the A50's
Bluetooth specification (Logitech's pages list only its own wireless).
Our adaptive `Rate` started low and climbed: the opposite of every stack
read. **The music image now does as Android does for a basic-rate
headset: bitpool 33 (225 kbps, headers counted) from the first note to
the last**, the stall skip (past 300 ms behind) its only safety net; the
link is measured each half second for the log only. The owner's song
plays 60 s (the chime, the song in 15 pieces of 4 s, the chime: "the sound
is played for such a short amount of time i can barely judge it"), and
halfway through the image sends Dell's own coexistence-off command
(`0xFE15`, enable byte 0, from Dell's TICoexDisable script; Wi-Fi is off
in this image) so the two halves measure the link with the radio's
coexistence as found and off. The A50's link delivered 198-231 kbps in
earlier runs, just at Android's 229: whether 33 holds without skips, and
what coexistence costs, are what run 27 measures. `emu-bta2dp-song` runs
the same on the fork with a made 62 s song. `Rate` and its simulator stay
in `rp_bt` (unused by the image) until the OS's service is designed.

**Run 27 (bta2dp-0027, 2026-12-10 evening): "sounds great!"** Paired
first try; the chime, 60 s of the owner's song and the chime played at
bitpool 33 throughout (sent 222-225 kbps, the radio delivering all of it),
never behind real time, nothing skipped. Sends waited on the radio only
during the chime (31% and 15% in the first two pieces, while the A50's
AVRCP and SDP set-up shared the link); every song piece after waited 0%.
Switching TI's coexistence off at 28 s changed nothing measurable (the
waits were already 0%): not this link's limit. The link carried up to
280 kbps while the radio had pieces to send, room above 33. The image's
longest stall while playing: 52 ms (10 windows passed over for it), the
lines held in memory.

**Runs 28 and 29 (bta2dp-0028, -0029, 2026-12-10 evening): the A50's
edge.** Run 28 found no headset in pairing mode within its minute (twelve
looks, three other devices). Run 29 played the chime at 33, the song's
0-28 s at 38 (252 kbps) and 28-60 s at 42 (272 kbps); the owner: "the
song cut out but it sounded good", the cut "at the beginning". The log:
for the song's first 16 s the link delivered 232-255 kbps with sends
waiting 55-62% on a radio buffer, the music fell behind and 304 ms were
skipped (the cut-out); from 16 s the same link carried 38 with 0% waits,
and 42 to the end with 0-8% waits, never behind; the link's best 310 kbps.
Run 27's chime and first song piece waited the same way (31%, 15%) at 33.
So the A50's link is slow for about 15 s after it connects (its reports
then free two buffers each, later one: the headset acknowledging less
often), then carries a third more. 42 is the A50's level: 45 (292 kbps)
would sit within 6% of the best. **The design from these runs:** the
chime and the song start at 33 (Android's level, played clean through
run 27's whole minute); after two 4 s pieces in a row with sends waiting
under 5% and the music never 50 ms behind, one step to the headset's
level (42 for the A50); a safety net drops to 33 at 100 ms behind, before
the 300 ms skip, and steps back after two clear pieces again. The OS
learns each headset's level and keeps it with its bond (roadmap M2).
Sending cost 45.7% of the processor in run 29 (the CPU feeding the
BTUART), encoding 5.5%: the BTUART's sends go to DMA (roadmap M7, so a
heavy game can't starve the music).

**Run 30 (bta2dp-0030): the slow start is the link's, at any level.** The
owner: "its cutting out A LOT at the beginning even during the beeps, it
fixes itself though". The chime and the song's first 4 s at 33 got
167-192 kbps from the link (sends waiting 69-72%), 1,558 ms skipped; from
8 s waits fell to 3%, the step to 42 came at 12 s and 42 played clean to
the end (270-275 kbps, 0-7% waits); the link's best 309 kbps. The link
set-up's answers (policy, DH5, role, hopping map: 44 of 79 channels) came
in only at 8 s this time (at once in runs 27 and 29). Four runs, one
pattern: the A50's link is slow for its first 8-16 s of streaming, by a
varying amount, then fast. **Design (rule 0):** the link warmed with
silence at the headset's level the moment the stream opens (SBC's frames
are one size at a bitpool, so silence loads the link as music does, and a
gap in silence can't be heard), judged each 2 s (sends waiting under 5%,
never 50 ms behind); after two clear windows the music starts at the
headset's level from its first note; not clear in 30 s, the music starts
at 33 and steps up when clear. The OS warms a headset's link as it
connects. Run 31 also reads the hopping map each piece and logs the
link's power-save mode changes, to name the slow start's cause.

**Run 31 (bta2dp-0031): the cause, ours.** The owner: "took forever to
start and it still keeps cutting out, it also ended suddenly, that was
one of our worse runs". The warm-up never ran clear (sends waiting
63-68% for 30 s, the link about 200 kbps), the music then fell behind
again, 6,170 ms skipped, and the A50 closed the stream. Every answer to
the link's settings (no power-save pauses, the 5-slot packets, the role,
channel checks) appeared only after the stream ended: `Host::send` keeps
the packets it reads while waiting for a radio buffer for `poll`, and the
music loop polled only when ahead of real time; on a slow link it is
never ahead, so the settings never took and the link stayed slow, a lock
of our own making. Run 30's answers came at 8 s, the moment its link sped
up; runs 27 and 29 got theirs early, and their links were fast early.
**Fixed:** the settings confirmed (at most 2 s) before the first note,
the kept packets served on every pass of the loop, and the warm-up taken
out (it waited on the wrong thing): the music at the headset's level
from its first note, the safety net kept. The same class in the other
images (rp-bthid, rp-bthfp) is checked in the audit (C-row below).

**Runs 32-42 (bta2dp-0032 to -0042, 2026-12-10): the A50's link has slow
spells; every change of level is a glitch; Windows Mobile is worse.**

| Run | Built | The link | Skipped | The owner |
|---|---|---|---|---|
| 32 | settings confirmed (599 ms), 42 with a net back to 33 | slow first 16 s; two steps up each fell back | 983 ms | "still cutting in and out at the beginning ... hitched more closer to the end" |
| 34 | fixed 33, the map learned (29 channels) | slow at the start and at 52-60 s | 975 ms | "hitched a little at the start ... overall it sounded ok" |
| 35 | fixed 28, the last map given | sends waiting 0% after the chime | **0** | "no mess ups this entire test" (and "VERY low effort") |
| 36 | DH packets only (no DM) | 84-90 kbps, waits 85% | 39,456 ms | "supper glitchy": DM's error correction is needed |
| 37 | 33, at most 4 of 6 radio buffers in flight | one 4 s spell at 171 kbps (16-20 s) | 937 ms | "just one big one" |
| 38 | dip to 23 on a slow window | no dip fired: its windows were passed over as host stalls | 1,555 ms | "cut out ... 4" |
| 39 | dip on waits alone | ~20 dips and recoveries | **0** | "cut out ... 3 times", "at the same spots" |
| 40 | fixed 31, map 20 channels | slow 0-28 s | 612 ms | "3 or 4 times" |
| 41 | 31, no map given | slow 0-32 s | (several) | "glitching and hitching more and more" |
| 42 | 31, scored map (40 given; the radio cut to 22) | slow the whole song (2.0 freed per report) | 5,546 ms | "a lot more than normal ... all throughout it" |
| 43 | 29, measured (failed-contact count, slot events) | slow even at link quality 255; no packets given up | 8,434 ms | "cutting out a lot", "Way worse" |
| 44 | 29, the base unplugged | not paired: the A50 X's Bluetooth is in the base | - | "bluetooth button isnt working without the base station" |
| 45 | 27 learned; SNR allocation, measured joint stereo | the chime slow (the headset opening AVRCP and looking us up), the song clean | 336 ms (chime) | "cracked during the first chime ... the entire song ... ran beautifully" |
| 46 | 27; music waits for the headset's set-up to go quiet | slow 0-16 s and 40-60 s, map 40 to 24 | 2,847 ms | "chime was clean ... 3 times towards the beginning", "alot at the end" |
| 47 | 25; each piece's map logged | slow 0-8 s until the radio dropped the 9 poor channels the seed had padded in, then 0% waits | 313 ms (this side's start) | "only once ... at the beginning" |
| 48 | 25; seeded with good channels only (33) | 0% waits every piece | 313 ms (this side's start) | "i dont think there were any cut outs" |
| 49 | 25; the clock started after the card read | 0-12% waits | **0** | |

Runs 45-49, measured: the music's own encoder is better (on the owner's
song, ffmpeg's decoder, the noise-to-mask ratio at bitpool 28 from 2.15 dB
to 0.26 dB, audible coding noise from 23.8% to 18.3% of the song's band
slices: SNR allocation and joint stereo chosen by each frame's error);
the start no longer collides with the headset's own set-up; the link
starts only on channels the kept scores call good (the padding to 40 was
the slow start: 47's per-piece maps show it ending as the radio dropped
those channels); and 47-48's 313 ms was this side's clock started before
the learned level's card read, not the link.

What the runs show, measured: the A50's link runs in two rhythms, one
buffer freed per report (fast, 260-300 kbps) and two (slow, 170-220
kbps); the share of slow time varies run to run, from none (35) to all
(42), at the same spot. Run 39 skipped nothing yet the owner heard a
cut-out at each change of bitpool: **the A50 glitches when the level
changes mid-stream**, so the level is held for a whole play. A map given
as the host's classification can only shrink (the radio learns on top of
it): 29, 25, 24, 21, 20 channels over runs 34-40.

**Windows Mobile, the same X51v, song and A50 (the owner, 2026-12-10):**
"WM was bad!", "it skipped like every 2 seconds". Dell's `bta2dp.dll`
(REA, `FUN_022cb918`, static) reads `BitPool` (default **39**; the
registry may set 2-250), `MinSupportedBitPool`/`MaxSupportedBitPool`
(14-80 if inconsistent), `SampleRate` (44,100 default; the ROM's
`A2DP\Settings` sets **48,000**) and `UseJointStereo`; it imports only
`BthNsSetService`, `BthGetBasebandConnections` and `BthIsProfileAllowed`
from the stack (no link settings of its own). About 258-270 kbps: past
what this radio carries to the A50 steadily.

**The A50 X's Bluetooth is in its HDMI base station, not the headset**
(the owner, 2026-12-10, with Logitech's support page: "the Bluetooth
receiver is built into the HDMI Base Station", made to mix a phone's
audio into the console or PC game audio at a desk; no Bluetooth without
the base powered). The chain is X51v, Bluetooth, the base, the base's own
link, the headset. Measured from our side (bta2dp-0043): link quality 255
of 255 and the signal in the ideal range in pieces where the base took
packets two at a time at about 154 kbps, the radio idle between them; no
packet given up on, no slot limit. Unplugging the base (bta2dp-0044) is
no test: the headset has no Bluetooth then. The A50 X is a relay that
half-listens, the hardest case among the owner's devices, not a
headset's typical link: the learned level settles it where the base
plays clean, and an ordinary headset or speaker (its radio in itself)
is the next device run (R670). **Ours at 28 played the whole
song clean (run 35); Windows Mobile can't.** The best sound on this link
is the most quality per bit at a rate it holds, so the fix (ADR-0033 M2):
one level a play, learned per headset between plays
(`rp_bt::a2dp::level`: up one after two clean plays with room, back to
the last clean level after a failed step up with 20 plays owed, two down
after falling behind at a held level), kept in the sealed bond (version
4, `bonds::Bond::level`); channel scores across connections, at least 40
channels given (`rp_bt::a2dp::channels`); and an encoder that spends the
bits better (next).

**Bonds kept on the card (R667, ADR-0033 R6).** `rp_bt::bonds`: up to 4
bonds (address, link key, kind, and a controller's report descriptor up
to 256 bytes, so a reconnecting controller needs no SDP), sealed whole
with ChaCha20-Poly1305 in `RetroPane/bt/bonds.bin`, the file's header
bound in as associated data and a fresh nonce from ADR-0029's generator
each write, under a device key of 32 random bytes in
`RetroPane/bt/device.key` (made once; a key file of the wrong length is
never replaced). A file that doesn't open is refused whole (not ours,
not genuine, malformed) and nothing in it is used. Windows Mobile's
Widcomm keeps link keys in the registry in the clear (platform.reg);
ours are sealed, and a copied card's bonds are useless without the key.
Until the OS lives in flash the key sits on the same card (R671).
`rp-bthid` keeps its bond there after its channels open.

**The OS's Bluetooth input (R667, `rp_bt_x51v::service`, in `rp-today`).**
At start the OS opens the bond store through its own card
(`OsFiles`, the image's card and read scratch: never a second owner of
the controller). No device key, no bonds, or a store refused whole: the
radio is never touched (ADR-0033 R7). Otherwise it powers the radio up by
Dell's sequence (`Power::Up`), runs TI's script read from the same card,
and turns page scan on alone (Write Scan Enable `0x02`: connectable,
never discoverable, R6). A bonded keyboard, mouse or controller that
wakes pages the X51v; `rp_bt::conn` accepts only an address in the
store, authenticates with its kept key and encrypts before any channel;
the device opens HID's two channels itself. Each pass of the OS's loop
takes at most one packet (`Service::poll`, never blocking; the radio's
flow control holds the rest). A keyboard or mouse with no descriptor kept
is put in the boot protocol; a controller's layout comes from its bond.
Reports become the shell's input: a keyboard's keys and a mouse's motion
through `rp_hid::keymap` into `Shell::typed` and `Shell::pointed`
(ADR-0033 P4, P5), a controller's left stick and buttons as the D-pad
(Cross Enter, Circle Back, Options Start, PS the program switcher;
Claude's call, the owner's delegation 2026-11-30, the PS4 controller's
button order). The mouse's pointer goes on the 2700G's cursor plane, its
32 x 32 picture written once into the VRAM map's `CURSOR` region. On the
way back to the loader the pointer is hidden and the radio powered down
by Dell's sequence. The service lives in a slot written from a constant
in the image, never on the stack: the first build made it on the stack
and moved it, 18 KB on top of the OS's 20 KB main frame, and overflowed
the 40 KiB stack at start (emu-today-bt, 2026-12-10). One device at a
time for now (the host's one link); `emu-today-bt` proves the whole path
in the emulator: a bonded keyboard reconnects with no prompt and drives
the Start menu to "Back to loader".

**Pairing inside the OS (R667, the Wireless app).** The app never holds
the radio, an address or a key: it names what it wants
(`rp_app::radio::Ask`: the switch, Find devices, pair device `id` with a
PIN, stop, fresh bytes) and the shell hands each to the OS's loop, which
does it without blocking and answers with `rp_app::radio::Note`s (the
radios' state, each device found and numbered, the search's end, the
generator's bytes, paired, wrong PIN, no answer). Find devices powers the
radio up when it is off (Dell's sequence, TI's script; the X51v stays
connectable only, never discoverable) and runs an inquiry with names
(`rp_bt::inquiry`, fed from the host's last event each pass); each device
is numbered once by address. Pairing a keyboard draws its 16-digit PIN in
the app from ADR-0029's generator, seeded from source A on the first need
(2 s; quality audit C113); a headset or mouse tries the fixed PINs, then
the owner's own. The OS pages the device with the PIN (`Host::page_to_pair`,
pairing open to that address alone), and once the link is authenticated
and encrypted keeps the bond as its kind with the name its search
answered (the store's version 2, `RPBOND2`, keeps a 32-byte name), makes
the device key on the first pairing, seals the store with a fresh nonce
and writes it through the radio's scratch (never the OS's stack), then
opens HID's two channels itself (a device opens them only when it
reconnects). A pairing gives up after 60 s; closing the app stops a search
or a pairing. The switch off stops the service, powers the radio down by
Dell's sequence and gives the BTUART back with its clock off
(`rt::give_btuart`), so it can come up again in the same run.
`emu-today-btpair` walks it on the OS card in the emulator: **passes on rp-v0.50.0 (2026-12-10)**: Wireless finds the keyboard, the OS seeds the generator beside the search, pairs with the app's PIN, makes the device key and keeps the bond sealed with its name. (The freeze before it, quality audit C114, was the emulator's timer model, not the OS: a match equal to the count fired at once and, periodic, forever; emulator.md.)

**Call audio (P-S5, `rp-bthfp`).** The audio gateway side of HFP 1.7 and
HSP, the voice carried over HCI (Rule 0 6 above). The headset's
Handsfree record (or, failing that, its Headset record) gives its RFCOMM
server channel (`rp_bt::sdp::rfcomm_channel`); RFCOMM's session opens
with credit-based flow (PN asked with CL 0xF), the channel with SABM and
MSC, and `rp_bt::hfp::Ag` answers the headset's AT commands (the service
level connection, its volume, its battery). The voice link is asked as
eSCO first (`HCI_Setup_Synchronous_Connection`, 8,000 bytes a second
each way, 16-bit linear PCM, CVSD on air: the 0x0060 TI's script writes
with `0x0C26`), plain SCO (`HCI_Add_SCO_Connection`) only if refused.
Voice packets go both ways as H4 type 0x03 (`rp_bt::sco`), 24 samples
(3 ms) a packet, paced at the voice's own rate since the BRF6150 keeps no
SCO flow control by default. The test plays a 1 kHz tone at 5% for 30 s,
measures the microphone, and counts and times every radio event in the
call (the 20-30 s click a user reported on Dell's ROM). **Open until the
X51v answers:** whether the BRF6150 hands SCO to HCI at all with TI's
script as it is: its `0xFE08` (fourteen bytes, `00 08 00 01 01 00 10 00 ff
00 10 10 ff 00`) sets the voice path with undocumented fields; if no
voice comes over HCI the image says so, and that answers P-S0's PCM
question. `emu-bthfp` runs it against the fork's headset (rp-v0.49.0):
**passed 2026-12-10**, the service level connection made, an eSCO link,
9,999 voice packets each way at 7,999 samples a second, the microphone at
RMS 1,637 (the model answers at twice the 819 the tone arrives at: the
tone whole), the battery read (70%). The emulator proves our side only;
the X51v's radio and the A50 are the device run's (R670 step 6).

The emulator (the fork's `x51v-brf6150`, rp-v0.46.0) models one connection
to device 0 (the keyboard, or with the chardev id `btpad` a controller)
or device 1 (the headset): legacy pairing (the keyboard takes any 16
digits, the others "0000"), encryption, L2CAP's channels both ways, an SDP
record (a gamepad descriptor, or an AudioSink), HIDP's SET_PROTOCOL, a
short script of input reports, echo answers, an A2DP sink accepting
AVDTP and checking every SBC frame's sync word and length, its ACL
pieces 100 bytes (reassembly met), Number Of Completed Packets per host
packet, and the radio waking the host by HCILL's 0x32 when it has
something to send. Assumed: Read Buffer Size's 339 bytes and 8 buffers
(the X51v's own numbers come from step 6). `emu-bthid` runs both devices
end to end: the keyboard paired with the generator's 16-digit PIN and
typing "hi", the controller with "0000" and its reports (R669 made the
generator run in the emulator, below).

**HCILL across a long quiet (R669, 2026-12-09).** The radio says it is
going to sleep (0x30) whenever nothing has been said for its idle time; a
host busy elsewhere (the generator's 2 s on the X51v) doesn't read it. The
host then sent Create Connection with the radio's notice unread, its
acknowledgement (0x31) crossed the radio's answer, and the connection's
event was lost. The host now reads whatever waits on the line before
every send (`Uart::drain`, a packet found on the way kept in the framer
for the next read), so the notice is answered and the radio woken first,
as HCILL asks and Linux's TI driver does; it reads only before a send, so
it costs nothing while the radio is quiet. The fork (rp-v0.47.0) also stops modelling the crossing
wrongly: the radio never sleeps with output pending, a command after its
0x30 calls the sleep off, and a wake while awake is still answered
(assumed, as TI's chips aren't documented here).

The owner's test devices (2026-12-09): a PS4 controller (P-S3) and a
Logitech Astro A50 headset with Bluetooth (P-S4; its Bluetooth may sit in
its base station, one review says; SBC is mandatory for every A2DP sink,
so ours fits whatever else it speaks). No Bluetooth keyboard or mouse.

### Every classic device, not only the owner's two (2026-12-10, R670; PC and emulator)

The owner (2026-12-10): the driver must work "with any and all bt headsets,
along with controllers, mice, keyboards". What the BRF6150 can reach is
fixed by its Bluetooth 1.2: every classic (BR) device; never a Low Energy
one (Xbox Series controllers, LE-only mice, LE Audio earbuds), nor EDR's
faster rates or secure simple pairing (a device that offers SSP still pairs
by PIN with a 1.2 host, as the core spec requires). Within that, what a
device can do that the owner's two don't, and what ours does about it:

| A device that... | Windows Mobile / Linux / Android | Ours |
|---|---|---|
| misses its first pages (busy with a base station or a phone: the A50, bta2dp-0023) | Widcomm reports a failure; BlueZ gives up after one page | paged again on silence only (0x04, 0x08, 0x0D, 0x17, 0x22, 0x3E), up to 10 pages (about the minute pairing waits); a refusal never (`retry_page`) |
| wants a PIN other than 0000 | WM asks the user; BlueZ and Android guess one PIN by name | 0000, 1234, 1111, 8888 tried in turn, each paged afresh (`FIXED_PINS`, `wrong_pin`); "repeated attempts" (0x17) waits 5 s before the same PIN |
| is a controller of any make | Linux: a driver per make; SDL: its controller list | its Device ID (SDP 0x1200) looked up in SDL_GameControllerDB's Windows rows (870 controllers, packed by `cargo xtask devdb` to `pads.rpdb`, 87 KB, streamed from the card a record at a time), its map applied to the report rp-hid read with its descriptor (every axis with its range, DirectInput's order) |
| needs a work-around | Android: `interop_database.conf` | Android's classic sections packed to `quirks.rpdb` (124 entries, 4.7 KB; by address prefix, name prefix, IDs or maker), looked up with the device found |

Proved: `retry_page` and `wrong_pin`'s cases and the fixed list
(rp-bt-x51v's tests); a headset missing three pages then pairing, and a
fifth try refused (rp-bt's tests, Links); the controller list packed from
the real downloads and read back whole and streamed in pieces of 1 to
4,096 bytes, a cut, padded or wrong-kind table refused (rp-devdb's tests);
the Device ID record read (rp-bt's tests). The fork (rp-v0.51.0) makes the
emulated headset miss its first page, the emulated controller want 1234
and answer a Device ID question with 5250:4B01, and emu-bthid's card
carries a one-row list in SDL's form for it: the check expects the PIN
fallback, the Device ID, the list's name and the game's names for its
buttons.

Since (same day, rp-v0.51.0 and rp-v0.52.0):

- **A headset with only the Headset profile** (HSP, no hands-free record):
  rp-bthfp asks for its headset service and gives it a voice link
  (`emu-bthfp`'s second run, fork id `bthsp`).
- **Android's quirks acted on.** In the images: no absolute volume (the PCM
  kept scaled here), no HF indicators (the bit left out of `+BRSF`, the
  line up at `+CMER`), a keyboard with a fixed PIN given the fixed ones,
  and a device that mustn't be guessed at given 0000 alone. Each Bluetooth
  check's card carries a list naming the emulated headset, and the check
  expects the lookup's line (the headset's two quirks; none for the
  keyboard and controller). rp-bt's tests cover both switches.
- **The OS uses the controller list.** After the HID record, the OS asks
  for the Device ID record on the same SDP channel and keeps the IDs in
  the bond: bond store version 3, 4 bytes more a device. Version 2 files
  still open, their IDs unknown, and are written as version 3 at the next
  save, so nothing has to be paired again. On every connect it streams
  `pads.rpdb` from the card for the controller's map. A listed
  controller's own A is Enter, B Back, Start Start, Guide the program
  switcher, and its D-pad or left stick the directions, whatever their
  button numbers. An unlisted one keeps the PS4's order, as before.
  `emu-today-btpad`: the fork's bonded controller (`btpadbond`)
  reconnects and presses buttons that are Start and A only through the
  list (Back and nothing in the PS4's order), and the check passes only
  if the Start menu reaches "Back to loader".
- **The OS pages a missed device again.** The Wireless app's pairing
  retries on the same silent statuses, up to 10 pages, as the images do.

Not yet: a mouse (the boot protocol's mouse layout exists; no image step
pairs one).

**Two devices at once, and a headset that answers back** (2026-12-15, from
the log of kit os-0038: an Astro A50, a PS4 controller):

- **Each device has its own channels** (R804). The stack kept one set of
  L2CAP channels, so a controller paired while the headset played got no
  answer on its control channel and left after 3.5 s. There are two lines
  now, told apart by their channel numbers, and the radio's buffers are
  counted for each link, so a headset's backlog never holds a button.
- **Two calls that cross are one link.** A bonded device called as it calls
  back gives one refusal and one connection; it keeps one place in the list.
- **The OS calls the headset it knows** at switch-on instead of only waiting
  for it.
- **A headset's echo of a volume is no turn of its wheel** (R807). The A50
  rounds a level to its own steps and reports the rounded one; taken as its
  wheel and sent on, it answered again: 499 level changes in one run, up to
  138 in 5 s, the sound garbled. The level its answer names
  is the one it is known to hold now, and a report is a turn only when it is
  neither that nor our own set.
- The fork models both: chardev id `bthspad` (a bonded controller and a
  bonded headset, each calling in) for `emu-today-two-links`, and `bthsvol`
  (absolute volume with its own steps) for `emu-today-hs-sound`, which
  fails on the code before the fix ("volume was set 6 times").

### Sound from the OS, games included (M6, M7; design 2026-12-11)

The test images play from one blocking program: find, pair, then a loop
that serves the radio and sends music. The OS can't stop its loop for a
second waiting on the radio, and Game Mode freezes the OS while a game
runs. What others do (findings, not the answer):

- **Android:** the A2DP source runs in the Bluetooth process. The audio
  HAL writes into a pipe, and a timer encodes every 20 ms and queues the
  packets; a queue that grows past its limit drops the oldest. The stack's
  threads keep running while a game plays, at normal priority.
- **Linux (PipeWire):** the Bluetooth sink node encodes in its data loop
  when the socket can take more, and steps the bitpool down when writes
  back up (our M3 safety net follows it).
- **Windows Mobile (Widcomm):** the A2DP wave driver hands the mixed sound
  to the stack's threads at normal priority. Under a heavy game the
  owner's A50 was choppy (2026-12-10), the threads starved.

**Ours.** M6: the OS's Bluetooth service (`rp_bt_x51v::service`) gets a
headset session (`sink`), a state machine its poll drives, never waiting:
a bonded headset is paged (or connects to us), its sink found by SDP, the
stream agreed by AVDTP, and media sent only when the radio has buffers
free (`Host::try_send`: a send that would wait is refused, and the music's
pacing holds the samples instead). The OS's sounds (the reminder chime
now, every program's later through ADR-0032's mixer) go to the headset
while one streams, and back to the speaker when it goes. The stream is
suspended after 5 s with nothing to play (the headset's own power saving)
and started again at the next sound. M2 (the learned level), M3 (the
safety net), the settle wait, the channel scores and the delay-report
rule move from the test image into the same session, so the OS and the
test image are one code.

M7: Game Mode keeps the OS frozen, so the session's media path is handed
to the game's runner with the rest of Game Mode's state (the link's
handle, the media channel, the SBC settings, RTP's sequence and time,
the level): the runner's mixer (ADR-0032) encodes its output into the
stream from the audio interrupt, the BTUART's sends go by DMA (run 29:
the CPU feeding the UART cost 45.7%), and the radio's events are read
for their freed buffers. Anything else the headset says waits for the
OS's return, except a suspend or close, which stops the music at once.
Checked in the emulator with the fork's headset and Half-Life, then on
the X51v with the A50.

**M7a, the BTUART's sends by DMA (research 2026-12-11).** What Dell's
`BTUartDMA.dll` does (Ghidra's decompile of the A08 file, local/re; a
finding, not the answer): it maps the BTUART's receive request (DRCMR4)
to channel 7 and its transmit request (DRCMR5) to channel 6, each with
two 2 KB buffers in a descriptor ping-pong; the descriptors move bytes
(DCMD width 1) in 32-byte bursts with start and end interrupts, and IER
bit 7 (DMAE) is set with the unit enable. Linux's `8250_pxa` and
`pxa-uart` never used DMA for this port; Android's TI stack sends by the
CPU. **Ours:** sends only (the receive side is the radio's few events
and freed-buffer counts in A2DP: run 29 measured the CPU's cost in the
sends, 45.7%), one channel from `dma_map`, a packet copied into a
cache-line-aligned buffer of a pair and handed to the channel, the next
queued behind it in the other, so the caller never waits on the wire
unless both are in flight; every byte the CPU writes itself (TI's
sleep protocol's wake and its answers) waits for the channel to finish
first, so the two never interleave. Dell's two receive buffers and
interrupts are left out: the polled loop reads 64 bytes of FIFO between
passes (run 29: no overrun at 921,600). The emulator fork models DMAE
and the transmit request (its 16550 keeps only IER's low four bits; the
fork keeps bits 6-7 itself, docs/hw/emulator.md).

**M7b, a game's sound to the headset (2026-12-11).** What the others do
(findings): Windows Mobile hands a game's mix to Widcomm's stack, which
runs beside the game in threads at normal priority; under a heavy game
those threads starve and the A50 skipped (the owner, 2026-12-10).
Android keeps its Bluetooth stack in its own process and the mixer's
output thread feeds it through a socket, at real-time priority; Linux's
BlueZ is the same shape (PipeWire's sink in its own thread). All three
keep a whole stack running beside the game. **Ours:** Game Mode freezes
the OS, so nothing of the stack runs; the shell hands the game the
headset's *running* stream instead, as a 40-byte record
(`rp_bt::handover`: the connection's handle, the media and signalling
channels, the agreed SBC settings and level, the radio's free buffers,
RTP's sequence and stamp), through the kernel's `SYS_HANDED` a word at a
time (the kernel never writes the game's memory). The runner's mixer is
unchanged: a software engine (`rp_audio::radio::SoftRing`) reads its ring
at 44.1 kHz on the OS timer exactly as the codec's DMA would, and what it
reads is encoded (`rp_bt::a2dp::Stream`, carrying on the OS's numbers so
the headset sees one stream) and cut into the radio's ACL pieces only
while the radio has a buffer free (`rp_bt::handover::Media`: a full radio
drops a packet, never waits). The radio's events are read for their freed
buffers; anything else the headset says (a suspend, a close, the link
lost) stops the music at once and is handed back for the OS to finish.
The line is the BTUART as the OS left it, sends by DMA on the BTUART's
channel lent through the kernel (`rp_drv_pxa_uart::dmatx`, one code for
the OS and the game), TI's sleep bytes answered as the OS's port does.
The kernel grants the BTUART's page only to a game it handed a record
(ADR-0039 rule 10). At the game's end the line is left with every send
finished and the radio awake, and the record goes back: the shell's
stream carries on (and pauses 5 s later, as after any sound). The shell
starts a paused stream before the game (up to 400 ms) so the game never
waits on the headset. Not run on the X51v yet; `cargo xtask emu-game
--xash --headset` pairs the fork's headset, plays Half-Life to it and
checks the stream comes back.

**M6c, the learned level in the OS (2026-12-11).** Found while building
M7b: the OS's stream started at the top of the headset's range and
stepped down mid-sound as its queue backed up (`Steer`, PipeWire's way),
the pattern the A50 cut out on (Windows Mobile's 39 skipped; each change
of level heard as a cut-out, bta2dp-0039). The OS now plays as the test
image does: the headset's learned level from its sealed bond
(`level::start`: 28 for a headset with none), held for the whole play
(`Steer::hold`; changed only between sounds), each play judged as it goes
(`level::Judge`: each 4 s piece's share of time the radio had no free
buffer while music was due, and audio lost past what the headset holds or
dropped for a full radio) and learned at the pause, the session's end or
the game's return (`level::learn`), the bond saved as installed. A game's
play comes back in the record's spare bytes and teaches the same level.
A chime alone (under 4 s of music) teaches nothing. The dip (the safety
net's mid-song step down) stays off, as the owner's ear ruled.

**Steps.** M6a the session and the bonded headset's connection, checked
by a new emulator walk (`emu-today-bta2dp`: Wireless, the bonded
headset, the chime heard by the fork's headset); M6b the OS's sounds
routed to it; M6c the learned level and the safety net in the session;
M7a the BTUART's DMA sends; M7b the runner's media pump in Game Mode;
M7c Half-Life on the fork's headset, then the A50.

### File transfer: OBEX Object Push and File Transfer (R677; research and design 2026-12-11)

**What the others do (read, not remembered):**
- **Windows Mobile on the X51v** (the user manual's page 100): Widcomm's
  stack offers GOEP and Object Push, no File Transfer; a phone can push one
  file in, nothing can browse.
- **BlueZ's obexd** (`obexd/plugins/opp.c`, `ftp.c`, read 2026-12-11):
  - OPP: a pushed object needs a plain file name (no `/`), a delete
    refused, the owner's agent asked unless auto-accept is set, the file
    written to one root folder; a pull gets only the default business card
    (`text/x-vcard`).
  - FTP: chosen by the Connect's Target UUID F9EC7BC4-953C-11D2-984E-
    525400DC9E09; folders listed as `x-obex/folder-listing`; SetPath's flag
    bit 0 goes up (refused at the root), bit 1 says "don't create"; a name
    is a plain name; a Put with no body deletes; Action copies (0x00) or
    moves (0x01) with the DestName checked never to climb past the root.
    No per-file question: a paired device browses the root freely.
- **Android** (`BluetoothOppObexServerSession.onPut`, GrapheneOS's mirror
  of AOSP, read 2026-12-11): a push with no Length is refused (Length
  Required), no name refused, the type taken from the name's extension and
  checked against an accept-list, the user asked with a timeout (no answer
  is a no), a refusal ends the session for every later object, a partial
  file deleted when a transfer fails. Android has no FTP server at all.

**Ours** (rule 0: what neither does):
- **Both profiles**, so a phone or a PC can push a file in (OPP) and a PC
  can browse, take, send, rename and delete (FTP) where Windows Mobile
  could only receive.
- **One codec, host-tested** (`rp_bt::obex`): every length checked against
  the packet, every header's form by its ID's top bits, UTF-16 names
  converted with unpaired surrogates refused, a packet past the size we
  advertised refused before it is read (security first: the peer's bytes
  are input like any other).
- **Names safe on FAT** (BlueZ checks only `/`): no `/ \ : * ? " < > |`,
  no control characters, not `.` or `..`, no trailing dot or space, none of
  DOS's reserved names (CON, NUL, COM1, ...), at most 255 bytes; a pushed
  file whose name is taken gets "name (2).ext" (Android's way) where FTP
  replaces, as a PC's copy does.
- **Asked first, never assumed** (Android's rule kept): an Object Push
  shows the sender, the name and the size, Accept or Decline, 30 s and no
  answer is a no; declined, the rest of that session is refused. FTP only
  from a paired device, and only inside the shared folder, never the OS's
  own files.
- **Space checked before a byte is written**: a Length past the free
  space is refused at once (Database Full); with no Length the write stops
  when the space ends, and a transfer cut short leaves no partial file.
- **Storage follows the install** (the owner's hard rule): the received
  and shared folder is `Bluetooth` on the card the OS runs from, or in the
  flash store on a flash install; the server reads and writes only through
  a `Files` trait, so neither the protocol nor its tests assume a card.
- **Streaming in packets, never a whole file in RAM**: a body goes to the
  file as it comes; a Get reads the file a packet at a time, and a folder's
  listing is written entry by entry as the packets go out.

Steps: O1 the codec and both servers on the host with their tests
(`rp_bt::obex`); O2 SDP records and RFCOMM channels in the OS's service,
the Files trait on the OS's storage, the Accept/Decline sheet in Wireless;
O3 the emulator's phone pushing a file and a PC browsing (the fork); O4 a
device run against a modern phone and Windows 11.

O2a (2026-12-11): a phone or a PC is a bond of its own kind (`Kind::Peer`,
major classes 1 and 2, code 5 in the sealed store); this host's two file
services are SDP records (Object Push on RFCOMM channel 9, File Transfer on
10, BlueZ obexd's numbers; any format taken, since the owner is asked for
every file); `rp_bt::share` is one peer's session: its SDP lookup answered,
RFCOMM as the responder, one OBEX session on the channel it opens (a second
closed), and each reply sent in frames of the agreed size only while the
peer's credits last, the rest waiting in the session (nothing dropped, no
queue elsewhere). It is made once in place in Bluetooth's scratch (28 KB:
`rp_hal_mem::uninit_in`), so the OS's budgeted RAM holds a pointer, not
the session. Found on the way: O1's server copied the 8 KB packet it was
answering, and read each Get's piece into an 8 KB buffer of its own, both
on the stack (twice the X51v's 4 KB frame rule; the host tests couldn't
see it); a request is now read where it lies and a piece read straight into
the packet being sent. Tested end to end on the host with a phone's RFCOMM
side: both services found by SDP, a 5 KB push in eight frames kept once
accepted, a 20 KB Get paced by credits, a link lost mid-push leaving no
file.

O2b (2026-12-11): the OS's service runs a peer's session (its link's
notes, channels and frames before the headset's and HID's; an offer
answered by the owner within 30 s or refused), and the shell's shared
folder (`shell/today/src/btshare.rs`): `Bluetooth` on the storage the OS
runs from, a pushed file written into one free run found first from its
Length and linked only when whole (a push with no Length refused before
the owner is asked, Android's rule), so a broken transfer leaves nothing.
**Found while wiring it: ADR-0033 P3** (the owner's vote) keeps the
built-in radio's PIN pairing to keyboards, mice and headsets, files and
networking waiting for a secure dongle; R677's design had missed it. So
file transfer is off on the built-in radio (`rp_bt::allow::files_allowed`,
a constant: this image carries none of its code, 29 KB), phones and PCs
aren't paired there, and the question is on the owner's sheet (keep the
vote, or allow files on the built-in radio knowing its pairing's
weakness). The stack check caught two more of O1's stack copies (a
folder path is 2 KB: `action` took a 10 KB frame, `set_path` 6.4 KB);
paths now change in place and a DestName resolves into the session's own
folder (rp-today's deepest path 74% again).

**Wi-Fi beside it (R673, built 2026-12-11; not yet run on the X51v).**
The OS's Bluetooth service tells the radio Wi-Fi's state with Dell's
Soft Gemini command (`0xFE15`, the bytes above, on or off with Wi-Fi's
power) and then the host's channel map (`0x0C3F`) with the joined
channel's 22 MHz (+-11 MHz of its centre) left out, so the hops leave
Wi-Fi's band from the first packet instead of after the radio's own
assessment (`rp_bt::coex`; at least 56 of 79 channels stay, the
specification asks 20). One command at a time, the next on the first's
Command Complete or after 1 s; told again at each power-up. The ACX100's
side is in [acx100.md](acx100.md) "Sharing the air".

**Wi-Fi on costs the music: researched (2026-12-17 night, R850; the
owner: "you didn't even research it").** What the sources say:
- **Dell (ROM a08, read 2026-12-09, acx100.md "Sharing the air"):** with
  Bluetooth's stack open, Wi-Fi's combo mode on, the firmware's rate
  fallback off, both contention windows at 15; the BRF6150 told by
  `0xFE15`. Ours (`rp_wifi::radio::share_air`) sets the combo bit only:
  rate fallback and the windows are left as the chip has them (the
  driver's own `Window::share_air` does the fallback, the OS's path
  doesn't use it).
- **TI** built this pairing (BRF6150 with the TNETW1100B, the ACX100) for
  2004's needs: a coexistence bus between the two chips, 802.15.2's
  packet arbitration, so a **voice** channel survives Wi-Fi
  ([TI's coexistence brief](https://www.ti.com/lit/po/splt145a/splt145a.pdf),
  [BRF6150 bulletin](https://www.ti.com/pdfs/vf/wireless/brf6150bulletin.pdf)).
  Its later Soft Gemini has a protective mode (Bluetooth's critical
  traffic first) and an opportunistic one (a fair share)
  ([TI E2E](https://e2e.ti.com/support/wireless-connectivity/wi-fi-group/wifi/f/wi-fi-forum/646890/linux-wl12xx-soft-gemini-protective-vs-opportunistic));
  Linux's wl1251 (the ACX's successor) turns it on and configures it
  (`ACX_SG_ENABLE` 0x32, `ACX_SG_CFG` 0x33,
  [acx.h](https://elixir.bootlin.com/linux/v4.2/source/drivers/net/wireless/ti/wl1251/acx.h)).
  The BRF6150's `0xFE15` parameters are documented nowhere found.
- **The industry:** a packet arbiter ranks traffic; where stereo music
  (A2DP, ordinary ACL data) ranks below Wi-Fi's own traffic, it drops out
  ([US8873418](https://patents.google.com/patent/US8873418); NXP's
  [AN13382](https://www.nxp.com/docs/en/application-note/AN13382.pdf)
  gives A2DP its own priority level). Mitigations named: the arbiter's
  parameters, and fewer Wi-Fi scans while audio plays.
- **Windows Mobile on the X51v itself:** users kept A2DP from skipping
  only by lowering the Microsoft stack's bitpool to 24
  ([XDA](https://xdaforums.com/t/you-have-skipping-or-other-problems-with-your-stereo-bluetooth-headphones-read-this.280454/)):
  Dell's own stack never carried more on this radio.

**What today-0163 measures (the same song, headset and level 19):** the
link freed **80-87 packets/s with Wi-Fi off, 60-65/s with it on**; level
19 needs about 57. **The host channel map was the same 32 channels in
both** (the kept scores already leave out channel 11's band), so
Bluetooth never hopped into Wi-Fi's band: the loss is not collisions on
the air but time the radio was not allowed to send, which is what the
chips' handshake decides. The link sat in sniff (800 slots) as each song
began and was taken out once; mode never changed again mid-song. No
Wi-Fi traffic was logged during the Wi-Fi-on song: **1405ea3b's reason
(the organizer's connection and a recording sent during the song) was
wrong**, those were 30-50 s before it; the change is kept (it keeps the
air clear if they do overlap) but proves nothing.

**The trial (R850, this kit):** while music plays to the headset with
Wi-Fi on, every 10 s the handshake steps through Wi-Fi's combo mode on/off
x Soft Gemini on/off (`image::coex_trial`), each 10 s line naming the
setting it measured: packets freed per second and time behind per
setting, the same song and air. If one wins, it becomes the setting; if
none differs, the cost is elsewhere (Wi-Fi's receive time, a shared
antenna) and the next step is measured, not guessed.

**What the trial measured (today-0165, kit 70069d4f, 2026-12-18 morning):** all
four settings 55-62 packets/s, against 80-87 with Wi-Fi off; one 10 s
sample each, so none wins and the handshake isn't the lever. The songs
were already at bitpool 19 (about 150 kbps) the whole time and still fell
214-1,036 ms behind. What differs from a game, which played clean to the
headset with Wi-Fi on: Wi-Fi took in 100-260 frames/s during the music
while "dozing", about 20/s under the game. The firmware's receive filter
(`2810`/`0F58`, wifistart-111) passes every network's beacons and
broadcasts; on the owner's channel 237 frames in 2 s (wifistart-124).

**The next trial (R850, kit after 70069d4f):** while music plays to the
headset with Wi-Fi on, every 10 s the receive filter alternates between
the firmware's and our network only (the first word's `0x0020`, which kept
to our network in wifistart-124, `Radio::rx_ours_only`), each line saying
`ours-only` and the frames taken. Wi-Fi stays connected (it is never
turned off for the music: the owner, "it needs to work with or without
the wifi reguardless"). If our-network-only frees the air, Bluetooth's
packets/s climb toward the Wi-Fi-off 80-87 in those lines.

**What it measured (today-0166, kit c109b76a, 2026-12-18):** the same song,
radio buffers the headset freed per 10 s: 576-580 before Wi-Fi joined
(played in real time), 302-328 with the firmware's filter, 323-377 with
our network only (Wi-Fi's frames taken 265-558 against 1,208-1,285): the
filter works, and buys about 10%. The music needs about 576 and got about
330, so it played 5-7 s of every 10 (the owner: "cuts out every second").
**The frames are not the cost.** The game in today-0165, same headset,
bitpool 19 and air, Wi-Fi connected, got 48 buffers a second (2,873 in 60
s) and played in real time; Game Mode never reads the Wi-Fi chip, the OS
reads it every pass. Hypothesis (unproven): the host's reads keep the
dozing chip awake, and an awake chip holds the shared air.

**Corrected the same day, against today-0165's lines (the owner: "look
into the direction you were going when it was 85% better"):** that run's
Wi-Fi-on lines freed 506-572 buffers per 10 s and played 9-10 s in 10;
every one of them had combo mode or Soft Gemini off (combo off: 553-572;
Soft Gemini off: 506; both off: 551-556), and none had both on. Today's
302-377 is both on. The first reading of today-0165 ("all four settings
55-62 packets/s, the handshake isn't the lever") compared them with a
wrong Wi-Fi-off figure; Wi-Fi off in that run freed 586-655, the same as
the good settings. **Both on together is what starves the headset.** The
kit after c109b76a never has both on under the headset's music and
alternates combo-off-Gemini-on with both off every 10 s to pick one;
reading the chip less often (unproven) is set aside until that is in.

**Measured and kept (today-0167, kit 39a76bd8, 2026-12-18):** with Wi-Fi
on, combo off with Soft Gemini on freed 586 buffers per 10 s, both off
572-575; both played 10 s in 10, 0-67 ms behind, the same as Wi-Fi off
(the owner: "the music sounded good with bt and wifi"). Kept: combo mode
off and Soft Gemini on while music goes to the headset, both on
otherwise (`image::coex_trial`). The same run's Half-Life went to the
speaker: the headset's stream, rested 20 s since the song's pause, didn't
start in the game's 400 ms; now up to 1.5 s, under the game's load.

**Two Windows Mobile-era articles (the owner sent them, 2026-12-18):**
- Werner Ruotsalainen, "You have skipping or other problems with your
  stereo Bluetooth headphones? Read this!", Pocket PC Magazine blog,
  2006-10-20 (web.archive.org/web/20070513172233/http://www.pocketpcmag.com/blogs/index.php?blog=3&title=you_have_skipping_or_other_problems_with).
  On the X51v's own Microsoft stack (AKU2+), a Plantronics Pulsar 590A
  went quiet 200-400 ms after a song started and came back 5-10 s later,
  while system sounds (clicks) played; with the Widcomm stack, or a lower
  `HKLM\SOFTWARE\Microsoft\Bluetooth\A2DP\Settings\BitPool`, it played:
  on the X51v only bitpool 24 or lower played clean, 25 skipped (his
  rule: kbps is about 6.5 x the bitpool). Widcomm's `LineSpeed`: 192
  kbps acceptable, 256 hard to tell from higher, 400-600 paused or went
  quiet. Fewer SBC subbands (8, then 4) cost less quality than fewer
  blocks. A Widcomm "FlowControl" hack was needed against playing that
  stops after tens of minutes. Claim (one writer, his headsets), and it
  agrees with ours: the X51v's radio has room for well under Windows
  Mobile's 39 (bta2dp-0037: 39 skipped "like every 2 seconds"); we start
  at 28 and fall to 19. **What it changes for us:** nothing in the
  bitpool (ours is already below his 24 when Wi-Fi is on, and still
  behind), which points the Wi-Fi-on loss at the air, not the bit rate;
  his "quiet after 200-400 ms, back in 5-10 s" is the shape of a stream
  the headset stops taking, the class R850's resync (SUSPEND, then START)
  answers in 70069d4f. Fewer subbands is kept as a lever if a headset
  ever needs a rate under bitpool 19 (Claim, untested here).
- Menneisyys (the same writer), "New power consumption tests (Dell x51v,
  HP hx4700, PLoox720, HTC Universal and Wizard)", AximSite, 2006-09-08:
  Bluetooth on and in use costs 1-2 mA on the X51v; Wi-Fi's power-save
  modes saved nothing while the card searched for networks; the 624 MHz
  devices' draw rose most under steady CPU load. Claim (acbPowerMeter,
  the device's own gauge). For us: a Wi-Fi radio that scans or listens
  to every network keeps the air and the battery busy alike, the same
  finding as today-0165's frames; R850's filter is aimed at both.

### Modern devices with old PDAs: the community's findings (R680, read 2026-12-11)

A community member's thread (Mastodon, March 2025, the owner's link) tried
keyboards on Windows Mobile 5+ iPAQs (111, 210, hx2495, hx2795b) and Axim
X50/X51 units, each under its own ROM's stack. Claims, not yet ours to
trust (verify-yourself rule): each becomes a test step when one is at hand.

| Keyboard | Its radio | iPAQs (WM's stack) | Axim X50/X51 (Dell's Widcomm) |
|---|---|---|---|
| Freedom Pro (folding, stand) | Classic, BT 2.0 era | connected | **refused** |
| Kensington Key Folio K39294 | Classic, BT 2.0 | connected | **refused** |
| Kensington Key Folio Pro K39357US | Classic | connected | connected, passkey 1234 |
| Arteck HB030B (sold new today) | Cypress CYW20730: Classic (BT 3.0 HID) and LE | connected | connected (X51v), passkey 1234 |

What it means for us:
- The two refusals came on every Axim and no iPAQ, so the stack (Dell's
  Widcomm build) refused them, not the BRF6150: our own stack is the fix.
  Both go into R678's discovery-and-connect measurement when one can be had
  (the cause to look for first: the keyboard's PIN or authentication order,
  its class of device, or a link-key type Widcomm's build rejects, read in
  the HCI log of our pairing, never guessed).
- A "Bluetooth 5" keyboard can still be Classic: what matters is a
  dual-mode chip (as the CYW20730). The device database (Phase 9) gets a
  "Classic HID: yes/no" fact per model, so the Wireless app can say before
  pairing whether an LE-only device can ever work (the BRF6150 is BT 1.2:
  LE-only devices never can).
- Passkey 1234 is already in our fixed-PIN tries (`pair::Flow`), and a
  keyboard is offered a fresh 16-digit PIN typed on it, which these accept.

## USB host

*The driver and what the X51v must still show: [uhc.md](uhc.md).*

| Fact | Confidence | Evidence |
|---|---|---|
| **Windows Mobile has no USB host drivers on the X51v**: only the function side (`usbfndrv.dll`, `SerialUSBFn.dll`); no OHCI, hub or class drivers | confirmed (static) | (D) file list and registry |
| The PXA27x has an OHCI host controller; its port 2 shares the sync connector's transceiver (`UP2OCR.HXS`), as the loader uses it to make the PC see an unplug | confirmed (device) | udc.md |
| **Whether the X51v can power a USB device** (5 V, VBUS, on the connector) is unknown: no driver ever needed it. If it can't, a powered hub or a cable with its own power is needed | unknown | to check: a multimeter on the connector with a host cable (owner), and the PXA27x's host power pins' functions as Windows Mobile leaves them (read-only probe) |

## Open questions

1. VBUS: can the X51v supply power on the connector, and is there a switch
   for it (a CPLD bit, a host power-enable pin)?
2. Is the BRF6150's PCM port wired to the WM8750 (which has one audio
   interface, already used by I2S) or unused?
3. ~~The BRF6150's power and reset lines~~ **answered (static, above):**
   CPLD `0x16` bit 3, `0x10` bit 2, reset `0x18` bit 0, the 32 kHz clock on
   GPIO10; the reset bit confirmed on the X51v 2026-12-09 (above).
4. HCI transport framing (H4, or TI's HCILL on top) and the baud rate
   before the script runs.

## A search takes the whole band (measured 2026-12-25, R673)

While the BRF6150 looks for devices (HCI Inquiry) the ACX100 carries next to
nothing: 1 to 3 echoes in 5.2 s, 5.1 s with no answer, whether or not the
two are told of each other (night-radios-rp-radios-3 and -4). Between slices
of a search the air comes back at once: 5 to 15 KB/s over a search in slices
of 0.32 to 2.56 s, with every echo caught by a slice lost.

With the ACX100 told to doze before each slice the access point keeps our
frames: 640 ms slices 640 ms apart lost nothing (143 round trips in 11 s,
twice), and 14 of 16 answers asked for right before a slice came after it
(night-radios-rp-radios-5). An inquiry doesn't always begin on the same
half of the 32 channels: over 10 fresh starts of the radio, eight such
slices found both devices nearby every time, the four times too that the
whole search first heard one after 2.56 s (night-radios-rp-radios-6).

## The BTUART's receive trigger and RTS (measured 2026-12-21, R945)

With hardware flow control on (MCR's AFE and RTS), the PXA27x UART drops RTS when its receive FIFO holds FCR's trigger level (ITL, bits 7:6). RetroPane's driver had ITL at its reset value, 1 byte, so the radio stopped after every byte until the OS's loop read it: the Bluetooth line carried about 400 bytes a second at 115,200 baud (today-0194 to today-0199: a PS4 controller's full reports 4 a second, its basic ones about 19, 176 in a 92 s Half-Life game; the loop read the line 190 times a second, the radio never slept). The FIFO now triggers at 32 bytes (FCR 0xC7), leaving 32 for what the radio sends after RTS drops. Source: measured on the X51v (line bytes per 5 s against passes); ITL's meaning is the PXA27x developer's manual's (FCR), not yet checked against a run at 32.


## One command at a time, and the reconnect it broke (2026-12-21, R945)

The BRF6150 grants one HCI command credit (Num_HCI_Command_Packets 1 in
its Command Complete and Command Status events). From today-0182
(2026-12-19, night) no bonded device reconnected at start-up or by its own
call; the A50 had done so in every run to today-0180 (Connected 2 to 14 s
after start-up). The change between them was R885 (f2cb7cd2, 2026-12-19
21:09): HCI_QoS_Setup sent the moment a link was made, with the link
policy and flush timeout, right behind the authentication ask. QoS Setup
asks the device over the air; the radio answered nothing after the link
was made (today-0202 to today-0207: 444 to 463 bytes heard and not one
more for 3 s, the line itself proved fine: RTS and CTS pins both asserted,
the radio's later searches answered), so the authentication, its retries
and Wi-Fi's notices all waited. Pairing went through only because the OS
was idle and its timing differed. Source: measured on the X51v
(today-0180 to today-0207 and the git history).

**Ours now:** the port keeps HCI's command flow control (Vol 4 Part E
4.4) for every part of the OS: a command goes when the radio has credit,
the rest are held back to back and sent as answers give credit back, a
command never answered gives its credit back after 1.5 s. The link's
sound settings (policy, flush timeout, QoS) are sent once the link is
secure, not as it is made.

The OS log's `link events` line: each entry is event << 8 | status (or
the call's link kind for 04): 04 call, 03 made, 05 lost, 17 key asked,
16 PIN asked, 18 key given, 06 authenticated, 08 encrypted, 0f a command
refused or the authentication's answer, 12 role switched. "last link
made": 0 taken, 1 bad length, 2 not a data link, 3 no call of ours, 4
failed. "commands held": commands that waited for the radio's credit;
"forced": credits given back by the 1.5 s wait.
