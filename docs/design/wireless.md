# Wireless: Wi-Fi, Bluetooth and their app (rule 0)

2026-12-08 Wi-Fi is Phase 6 (ROADMAP, R569); Bluetooth is Phase 9's
line, started now with it. The chips' facts:
[hw/acx100.md](../hw/acx100.md) (TI ACX100, 802.11b) and
[hw/bluetooth.md](../hw/bluetooth.md) (TI BRF6150, Bluetooth 1.2).
Bluetooth's peripherals design is ADR-0033 (P1-P5 accepted 2026-10-18).

## Rule 0, part by part

Each row: what Windows Mobile (Dell's drivers, Microsoft's stack) does, a
finding; what we build; why ours wins. What only a measurement on the
X51v can settle is said so.

### Wi-Fi

| Part | Windows Mobile | Ours | Why ours wins |
|---|---|---|---|
| Descriptor reads | byte by byte through the slave registers, four register accesses each (nine reads per sent frame's result) | a descriptor's 52 bytes in one auto-increment block read, the control byte written alone | the same facts in about a ninth of the bus accesses; measured on the X51v |
| Receive interrupts | one per Nth frame (`ACXUseInterruptThreshold`), up to 10 passes per interrupt | every ready descriptor taken in one pass, the interrupt left masked while the ring is being emptied (as NAPI does) | no frame waits for the Nth; no interrupt per frame under load |
| Security | WEP and WPA-TKIP (2005) | WPA2-CCMP in software (`rp-crypto`, built, IEEE and RFC vectors pass), WPA3-SAE where the firmware lets the host build management frames (the firmware handles no management subtype, acx100.md; built 2026-12-09 and host-tested: constant-time P-256, hash-to-element and hunting and pecking, the 4-way handshake under AKM 8 with PMF's IGTK required, the driver's SAE join; joined on the X51v with the access point 2026-12-09 (R643, R644), PMF's SA Query both ways (R660), and the app says joins (R647)) | modern networks; WEP and TKIP never offered |
| 802.11b only | silent failure on an access point that refuses 802.11b rates | the scan reads each network's basic rates: a network that refuses 1-11 Mbit/s is shown with why ("this network doesn't let 802.11b devices join") and what fixes it | nothing fails silently; the user knows to turn on the router's legacy rates or use the dock |
| Scanning | an active scan each time | passive listening with the last results kept, a probe only for the user's hidden networks, channels in order of where each known network was last seen | joins a known network sooner, sends less |
| Power | HTC's power save by fixed thresholds | the radio woken once for every app's questions (apps-and-packs.md), power save by the network's DTIM between | the radio asleep whenever nothing needs it |
| Fallback | none | the dock's relay (R132) whenever Wi-Fi isn't joined | apps always have the internet when the dock is there |
| Firmware | read from `\\Windows` | the user's own copy (tools/romdump), checked whole before a byte reaches the chip, read back after the download | a damaged file is refused, never half-loaded |

### Bluetooth

| Part | Windows Mobile | Ours | Why ours wins |
|---|---|---|---|
| The radio's set-up | TI's script run by Microsoft's transport | the same script (the user's copy, TI's own commands for this chip and ROM), checked whole, each answer waited for, the port raised to 921,600 with flow control as it says | TI's patches are the chip's own; nothing guessed |
| Host stack | Microsoft's (2005), profiles as Dell shipped them | our own small stack in Rust: HCI over the UART (H4, with TI's sleep protocol), L2CAP, SDP, RFCOMM, then HID (keyboards, mice), A2DP (SBC encoded on the CPU), HFP/HSP and AVRCP (ADR-0033) | no Microsoft code; one stack checked against the specification's tests; only the profiles ADR-0033 allows |
| Pairing | Bluetooth 1.2: the PIN (E0) only, often `0000` | the PIN still (the radio has no Secure Simple Pairing, a hardware fact), but a keyboard is paired with a random 16-digit PIN typed on it; the app says plainly when a device can only use a fixed PIN | as strong as this radio allows, said honestly |
| Sharing the air with Wi-Fi | Dell's drivers (read 2026-12-09, acx100.md "Sharing the air with Bluetooth"): while Bluetooth's stack is open, the ACX100's combo mode on (FEATURE_CONFIG `0x400`), rate fallback off, both contention windows at 15; the BRF6150 told Wi-Fi's power by TI's `0xFE15`; the registry's `BThWlanCombo*` never set | the same switches only while Bluetooth is on the air (a link, an inquiry, a page), the firmware's own fallback read and given back (`rp_drv_acx100::Window::share_air`); `0xFE15` as Dell sends it, and Bluetooth 1.2's host channel map marking Wi-Fi's 22 MHz bad (`rp_drv_brf6150::coexist::afh_map`) | Wi-Fi keeps its full rate whenever Bluetooth only listens; Bluetooth's hops stay off Wi-Fi's channel while both are busy, which Windows Mobile never told it |
| Low Energy | none (the radio predates it) | none: a hardware fact, said in the app | |

### The app

| Part | Windows Mobile | Ours | Why ours wins |
|---|---|---|---|
| Where it lives | three places: Connections, Network Cards and Dell's WLAN Utility for Wi-Fi; a separate Bluetooth applet | one program, **Wireless** (`rp-app-wireless`), its Wi-Fi and Bluetooth pages, opened from Settings' two applets and from the status bar's Wi-Fi mark | one place for both radios |
| Networks | a list of names | each network's signal, security, and whether it lets this X51v join (802.11b, WPA2 or WPA3), the known ones first | the user sees why before trying |
| Devices | a list of names | each device's kind (keyboard, headset, mouse), what it can do here, and its battery where it reports one | |
| Both radios' state | separate switches | one screen: each radio on or off, what it is joined to, the dock's relay as the fallback | |

The look is the user's: mock-ups drawn by the app itself (`cargo xtask
ui-preview`, light and dark together) before it's built further.

**The pick, 2026-12-08: B, two chips.** The program opens on layout B; A
stays in the code only as `Layout::OnePage` for its tests and is drawn no
more.

**Opened from the OS (2026-12-08):** Wireless is program 8
(`APWLS`, `rp_app::system::WIRELESS`): Settings' Wi-Fi row opens it
(`Place::App(WIRELESS)`), its Bluetooth row on the Bluetooth chip
(`Place::Bluetooth`, `INTENT_BLUETOOTH`). It has no Start row; emu-happy
opens it from Settings' Wi-Fi row (step 1b). The status bar's Wi-Fi mark
comes with the mark itself (the radio's state is drawn once the driver
reports it).

**Built 2026-12-08** (`apps/wireless`, 6 tests: every row reached by the
D-pad and the stylus in both layouts, the networks' order, a network's
details opened and closed). The two layouts for the pick, sheet
[mockups/wireless/sheet.jpg](mockups/wireless/sheet.jpg) (light above,
dark below; `RP_PREVIEW_ONLY=wireless cargo xtask ui-preview` draws them
again):

- **A, one page:** Wi-Fi (its switch, the dock's row, the networks), then
  Bluetooth (its switch, the devices, Find devices), scrolled 1:1 on the
  shared list. Left and right on the D-pad move between columns, as
  everywhere.
- **B, two chips:** WI-FI | BLUETOOTH under the title; each page shorter,
  the left softkey Scan or Find by the page; the D-pad's left and right
  change page.

Both: a network row shows its signal bars (dim when it can't be joined),
its security and its fit in words; a tap opens the row under it with the
one thing to do (JOIN, FORGET, LEAVE or HOW). The fonts carry ASCII
only, so notes use commas, not middle dots.

**An incoming file (R677 O2c, built 2026-12-11; off on the built-in radio
by ADR-0033 P3 until the answer or the dongle).** A paired phone or PC
offering a file opens Wireless on the Bluetooth page (the shell opens
program 8 for it and says the offer each pass until it is answered),
which shows INCOMING FILE in place of the devices, as pairing does: the
file's name, its size and who sent it, then DECLINE (left, also the right
soft key) and KEEP. KEEP starts the transfer ("kept only once it's
whole"); the result (kept in the Bluetooth folder, or not kept) waits for
DONE. No answer in 30 s is a no (the service's timer). The D-pad's left
and right stay on the two keys while it shows.

| | Windows Mobile (Beam) | Android | Ours |
|---|---|---|---|
| Where it asks | a modal box over any program | a notification, easy to miss | the Bluetooth page, brought forward |
| Before the answer | the name only | name and size | name, size and the sender's bond name |
| "Accept all" | a switch that keeps every file unasked | none | none: every file asked |
| A broken transfer | the part left on the card | the part deleted | nothing in the folder until whole (its space claimed under a name of its own from the first packet, freed at once if it breaks, R1162) |

Two layouts for the pick: A, a row like a device's with the keys under it
(`r677-offer-a-card`); B, one glass panel with the name large
(`r677-offer-b-sheet`); and the result (`r677-offer-kept`), each light and
dark (`RP_PREVIEW_ONLY=r677-offer cargo xtask ui-preview`).

### A network added by hand (a hidden one)

Windows Mobile's Add New asks for the name, a "hidden network" box and
the key on its Network Key tab; Android's Add network asks for the name,
the security and the password, with "hidden network" under the advanced
options; iOS's Other... the same. A hidden access point's beacons carry
no name, so a phone finds it only by asking for it by name: a directed
probe. Windows Mobile and Android before 2017 sent directed probes for
every saved network, which tells anyone listening every network the phone
knows; Android 8 sends them only for networks marked hidden.

| | Windows Mobile | Android | Ours |
|---|---|---|---|
| What is asked | name, hidden box, authentication, encryption, key | name, security, password, hidden (advanced) | name, password; hidden asked plainly; the security found from the network's own answer |
| Probes by name | every saved network | hidden ones only | hidden ones only |
| Where the hidden mark lives | the registry, plain | the configuration store | the sealed store, the name's length byte's top bit (the file's size unchanged) |
| Several hidden networks | one directed probe each, every scan | the same | the newest marked hidden, one probe a channel (the shell's RAM holds one name; the saved list holds 4-byte marks) |

Ours asks one thing less (the security comes from the probe's answer,
as the joins already read it from beacons), leaks no saved network that
isn't hidden, and keeps the mark sealed with the passphrase.

### An address set by hand

Windows Mobile's Network Adapters page sets, for the adapter as a whole,
"Use server-assigned IP address" or a specific address, subnet mask and
gateway, and on its Name Servers tab DNS, alternate DNS and two WINS
servers; a change asks for a soft reset to take hold. Android sets it per
network (IP settings: DHCP or Static: the address, gateway, prefix length,
DNS 1 and 2) and takes it at the next join.

| | Windows Mobile | Android | Ours (built 2026-12-11) |
|---|---|---|---|
| Kept for | the adapter, every network | each network | each network, by its name's mark |
| Takes hold | after a soft reset | the next join | at once: the network rejoined |
| A clash with another device | not checked | not checked | the address asked for first (RFC 5227's ARP probe, tuned for Wi-Fi: two probes 300 ms apart, then a second, a clash found in 1.3 s instead of RFC 5227's ~6; the DHCP path today only announces its address), a clash said plainly and not retried |
| Name servers | by hand or the server's | the same | the same; by hand on a DHCP network too |
| WINS | two servers | none | none (no NetBIOS on the X51v) |

Built in the session as a lease that never ends (`dhcp::Client::fixed`:
the DHCP client's bound state with the address given, never renewed), so
CHECK, PING and DETAILS work the same. The page opens from an open
network's IP SETTINGS row (a saved or joined one, so a network with no
DHCP server can be set before it is joined); each field typed on the
X51v's number keys, DONE to the next, SAVE after the last; a mask that
isn't ones then zeros, an address at the subnet's ends, a gateway off
the subnet or a malformed name server is said on the page, not sent.
Kept in `RetroPane/wifi/address.bin` (`rp_wifi::manual`: a 25-byte
record per network by its name's mark, eight kept, not sealed: nothing
in it is secret, and the sealed store's format is untouched); FORGET
removes it with the network.

### Power save (Dell's Power tab)

**What the others do (findings).** Dell's driver keeps one mode in the
registry (`dot11PowerMode`) and HTC's fixed thresholds
(`HTCPowerSaveTimeout`, a Tx and an Rx count) for when to doze; it
refuses to power the radio on a low battery (acx100.md, the bring-up).
Linux's mac80211 dozes by "dynamic power save": awake on every send,
asleep again after `dynamic_ps_timeout` (100 ms by default) with no
traffic, the PM bit told to the access point by a null-data frame
(802.11-2020 11.2.3). Android turns power save on whenever the screen is
off and lets a streaming app hold the radio awake (a high-performance
lock).

**Measured here.** The ACX100's own power save, given the association ID
(setting `0x000A`), the power block (setting `0x0002`, `80 00 01 1E 00
00` on) and the option word's bits 0-2, then a null-data frame with the
PM bit: pings 10 of 10, median 20.7 ms (16.1 awake), ~35 mA less idle on
battery (wifistart-96..106). The first pings after it is turned off were
lost until the link answered ARP on group frames (R658 (b), R661, built).
Our interrupt sleep (R657) saves ~185 mA of idle Wi-Fi's draw, which is
still 588-599 mA against Windows Mobile's 341-350 (the right scale,
battery.md, 2026-12-25); power save is on top of that.

**Ours.** Three choices on the Wi-Fi page, as Dell's: *Auto* (the
default), *On*, *Off*.
- *Auto*: dozes after 2 s with nothing sent by us, and at once when the
  screen goes off; awake again before the first frame an app sends (the
  null-data frame first, so the access point delivers what it held).
  Linux's 100 ms suits a laptop's radio; each change here costs three
  firmware commands and a frame over the X51v's slow bus, so 2 s keeps a
  weather fetch's whole exchange (DNS, TCP, TLS, the reply) awake while
  every idle second still dozes.
- *On*: dozing whenever joined (sends still go at once; replies wait for
  the next beacon, about 100 ms).
- *Off*: never dozes (the lowest latency, for a game on the network).
- Bluetooth's coexistence bit (R673) and the doze bits live in the same
  option word: the radio keeps both, so turning Bluetooth on never wakes
  the Wi-Fi and dozing never drops the coexistence.

- A stream playing (internet radio, the PC's stream) holds the radio
  awake in *Auto* and *On* alike, as Android's Wi-Fi lock for a
  streaming app: dozing, each frame would wait a beacon and the music
  would starve.

**Wi-Fi off on a low battery** (`rp_wifi::low`). Dell's driver refuses
to power the radio on a low battery and nothing more: a radio already on
runs until the battery dies, and nobody is told. Ours turns a running
radio off at 5% off the dock (the battery warning comes at 10%, so there
was a chance to dock first), says why (and on the Wi-Fi row "Off: the
battery is low, dock it to turn it on"), refuses a switch-on with that
reason, and gives the radio back by itself once docked or charged to
10%, only if it was on when it was cut (turned off by hand meanwhile, it
stays off). The gap between 5% and 10% keeps a reading that wobbles from
switching the radio on and off.

**Why ours wins.** Windows Mobile's thresholds are fixed numbers from
2005; ours dozes on idleness and the screen, wakes before the app's own
frame (no first reply lost to a dozing radio), keeps Bluetooth's
coexistence. (Until 2026-12-25 this said our idle draw was ~65 mA under
Windows Mobile's: a wrong meter scale. It is ~245 mA over: battery.md "The
current's scale".)

## Order

1. **Wi-Fi's chip on the PC:** the memory map read, the queue
   configuration, the receive and transmit rings in `drivers/acx100` and
   the emulator's model (the fork), checked by a frame sent and one
   received in `emu-wifistart`.
2. **Bluetooth on the PC:** the TI script checked and run, HCI over the UART (`drivers/brf6150`), a model of the chip's HCI answers in the emulator, the controller's address read. **Built 2026-12-08:** `rp-btstart` (six steps, power as found) and `emu-btstart` on the fork's BRF6150 chardev (rp-v0.40.0): the version names the script, the script runs answer by answer, the address is read; every wait in the ROM's script is a plain Command Complete, as the model answers. Step 1 likewise: Windows Mobile's whole bring-up and a passive scan (acx100.md "The bring-up", `emu-wifistart`). **Built 2026-12-09 (the emulator):** joining (`rp_drv_acx100::join`: JOIN in Windows Mobile's layout, open authentication, association), WPA2-Personal's join (the network's RSN element kept and judged, ours in the association, `Unsupported` for WEP, WPA and RSN networks without CCMP and PSK), CCMP in place (`rp_wlan::ccmp`, the IEEE's Annex J.6.4 vector) and the access point's side of the handshake (`rp_wlan::authenticator`, xtask only). `emu-wifistart` step 8 joins the model's open RetroPane-AP; over the model's air (the fork's `air` chardev) xtask plays RetroPane-WPA2 in Rust and step 9 agrees the keys and sends and opens frames sealed each way and by the group key. The station's nonce is a test constant until ADR-0029's generator (R632). Step 10 runs `rp-net` over the sealed link: an address by DHCP with Rapid Commit (two messages, not Windows Mobile's four), announced by gratuitous ARP rather than probed, the gateway found by ARP and pinged. **Built 2026-12-09 (the host):** Wi-Fi and Bluetooth sharing the air (Windows Mobile's coexistence read from both drivers; ours on only while Bluetooth is on the air, plus Bluetooth 1.2's channel map), and `rp-bt`'s channels: ACL reassembled in place, L2CAP's signalling both ways, the profile allowlist refusing any other PSM at the connection request (ADR-0033 R11), 20,000 random signalling packets in the tests. Links (`rp_bt::conn`): connections taken only from bonded devices or the one being paired, every link authenticated and encrypted before a channel, unit keys refused, the PIN given only while pairing that device. SDP's client (`rp_bt::sdp`): a service's records in one request, its PSM and HID report descriptor read. `rp-hid`, the one HID parser for USB and Bluetooth (ADR-0033 R1): a fixed table of the fields the OS uses, the HID specification's keyboard and mouse read as the boot layouts read them, ErrorRollOver passed over, hostile descriptors refused. HIDP's two channels (`rp_bt::hidp`). RFCOMM for the headset profiles only (`rp_bt::rfcomm`, 2026-12-09): no virtual serial ports, a channel only to a registered HFP or HSP server channel or one asked for here, credit flow control required. The headset's control channel (`rp_bt::hfp`, this side the audio gateway): the service level connection, volume, the button, and the headset's battery by HFP 1.7's HF indicators or the common extension, for the device row; no phone features claimed. A2DP's signalling (`rp_bt::avdtp`, this side the source, either side starting): SBC agreed at 44.1 kHz as a bitpool range with 53 at the top, so the encoder can step down while Wi-Fi shares the air without renegotiating. The SBC encoder (`rp-sbc`, 2026-12-09): fixed point, 8 subbands at 44.1 kHz, the bitpool per frame; its 80-tap prototype measured against ffmpeg's decoder (`tools/sbc/probe.py`) and confirmed by Windows Mobile's `sbc.dll` table; every mode and allocation decoded by ffmpeg with gain 1.001 (`tools/sbc/check.py`), joint stereo at bitpool 53 38.6 and 33.9 dB against ffmpeg's own encoder's 32.7 and 27.6 at the same bitpool; its cost on the device is R636. A2DP's media (`rp_bt::a2dp`): RTP packets filled to the headset's channel, the bitpool steered by the radio's queue. AVRCP (`rp_bt::avrcp`): the headset's buttons as media keys, AVRCP 1.4's absolute volume where it has it. Keyboards and mice to input actions (`rp_hid::keymap`, ADR-0033 P5 A): arrows and Enter as the D-pad, Esc as back, the Windows key for Start, Alt+Tab, Ctrl+C/X/V/Z, media keys, US typing with Caps Lock's light, key repeat, the mouse. A2DP's stream (`rp_bt::a2dp::Stream`): the mixer's 44.1 kHz stereo in, SBC frames at the steered bitpool, packets out, the volume left to the mixer's per-output volume (ADR-0032). The user's bass and treble in software for a Bluetooth output (`rp_audio::tone`, ADR-0032 condition 12): the codec's steps and corners, built at compile time, before the limiter, a flat setting bit-exact; the A/B against the codec is R637. The shell takes
   them (`Shell::typed`, 2026-12-09): arrows and Enter as the D-pad, typing and Ctrl+V through the on-screen keyboard's own path into the field with focus, Esc pressing a leaving softkey or going Home, the Windows key opening Start, Alt+Tab between Today and the last program, Ctrl+C/X/Z to the program (`Event::Shortcut`); the report-to-shell link in the image is R639. A mouse (ADR-0033 P4, 2026-12-09): `Shell::pointed` takes each report; a 32-pixel arrow on the 2700G's cursor plane (`layers::cursor_show`, `cursor_move`, `cursor_hide`, written as run blend-0008 proved) shows while it moves, fades after 2 s by the plane's alpha, goes at a stylus touch; the left button is the stylus's tap and drag, the right a 650 ms tap-and-hold, the wheel the D-pad's up and down; the pointer's speed is fitted to the panel (under a third of a pixel a slow count, up to two a fast one, the sub-pixel rest kept). Its look is item 8 on the sheet. A headset's sound (ADR-0032 S6, 2026-12-09): the mixer writes its ring as for the codec, and `rp_audio::radio::SoftRing`, the mixer's DMA engine in software, reads it at an exact 44.1 kHz from the millisecond clock for `a2dp::Stream`; the rewrite ahead, the limiter and the end-of-sound stop work unchanged, and a click mixed into music is heard on a headset bit for bit as the codec would play it (tested). The user's bass and treble run in software for that output only (`Mixer::set_tone`, after the sum and before the limiter, ADR-0032 condition 12), their filters' state kept at each rewrite point beside the chain's. The loop's side (2026-12-09): `SoftRing::feed` hands everything due to `a2dp::Stream` in 128-frame blocks, and the chain (`services/bt/tests/headset_chain.rs`) delivers every frame in order with the RTP numbers unbroken through a 250 ms stall of the loop; the bitpool now steps down only when the radio's queue stays past the backlog for 200 ms (then every 50 ms), so a catch-up burst after a late wake no longer costs seconds of lower quality, as it does where the bitpool is judged at hand-over. Next on Bluetooth: the audio service routing its Bluetooth output to the stream; the pairing screen with ADR-0033 P3's notice and a random 16-digit PIN in the Wireless app: the flow under the screen is built (`rp_app_wireless::pair`, 2026-12-09): the notice word for word before every pairing, a keyboard given a fresh 16-digit PIN on every try, a headset or mouse tried on the common fixed PINs (0000, 1234, 1111, 8888) before the user is asked for its own, anything else refused; the page itself built in layout B (2026-12-09: the notice, a keyboard's PIN in four groups, the fixed-PIN tries, a keypad for the device's own PIN, every key by D-pad and stylus, left and right kept on the page while pairing), its look on the sheet ([mockups/wireless/pairing-sheet.jpg](mockups/wireless/pairing-sheet.jpg), `RP_PREVIEW_ONLY=wireless-pair cargo xtask ui-preview` then `tools/mockups/pairing_sheet.py`). TCP's client and DNS's stub resolver in `rp-net` (2026-12-09, host-tested); TCP's SACK both ways (out-of-order segments held in place and reported; the peer's SACK blocks steering resends, a hole a duplicate ACK). Transmit rate control in `rp_wlan::rate` (Windows Mobile's read from `tiacxwln.dll`; ours chooses on decayed counts with a confidence bound). The app's side of the radios (2026-12-09): a scan's beacons merged into one row a name with the strongest signal, each judged as the driver judges it (WPA with TKIP refused, WPA3-only and account sign-in networks said plainly), a device's kind from its Class of Device, the join time shown; the radio service that feeds it waits on the radios' power-on. Next: the dock relay's traffic over the air (ROADMAP Phase 6's TCP/IP line), and the radio's power-on in test images (the answer on the recorded sequences).
3. **The app:** `rp-app-wireless`, its two pages with sample networks and
   devices, the mock-ups for the user.
4. **The X51v:** one step per kit (the firmware up; a scan; Bluetooth's
   address), each with the ready.

## Build list

| Item | From | Status | Code | Id | Level | Proof |
|---|---|---|---|---|---|---|
| Wi-Fi and Bluetooth switches, each radio's state on Today's Wireless card | wireless.md "The app" | built | apps/wireless/src/lib.rs, shell/today/src/oswifi.rs | b1 | code | test apps/wireless/src/tests.rs::every_row_is_reached_by_the_stylus_and_the_switches_work |
| Networks heard, strongest first, with signal and lock; the saved one joined by itself | wireless.md "Wi-Fi" | built | apps/wireless/src/lib.rs, shell/today/src/oswifi.rs | b2 | code | test apps/wireless/src/tests.rs::forget_on_a_saved_network_asks_the_os_and_drops_its_mark (shown) |
| Devices: search, pair by PIN or notice, connect a headset, forget, TEST a headset | wireless.md "Bluetooth" | built | apps/wireless/src/lib.rs, shell/today/src/main.rs | b3 | code | test apps/wireless/src/tests.rs::a_paired_headset_connects_tests_and_lets_go_through_the_os (pen) |
| Connection check: the router pinged, a name looked up, the internet pinged, each time shown and the hop that failed named (2026-12-11) | 2026-12-11 | built | services/net/src/check.rs, shell/today/src/oswifi.rs, apps/wireless/src/lib.rs | b4 | X51v | today-0014.txt:1219 "wi-fi: the check: Answers { router: Ms(11), lookup: Ms(3), internet: Ms(30) }" |
| Disconnect from Wi-Fi in one obvious tap, not behind the row, and CONNECT to join again (2026-12-11) | 2026-12-11 | built | apps/wireless/src/lib.rs, shell/today/src/oswifi.rs | b5 | X51v | today-0014.txt:1247 "wi-fi: up: joined at Some(339) ms, address (address) at 1495 ms" |
| JOIN a network heard: its password typed on the X51v's keyboard (dots, SHOW), kept sealed under the device's key; a wrong password said and not retried every 5 s | WM's network key | built | services/wifi-x51v/src/saved.rs, shell/today/src/oswifi.rs, apps/wireless/src/lib.rs | b6 | X51v | today-0014.txt:2976 "wi-fi: up: joined at Some(343) ms, address (address) at 1398 ms" |
| Every key does something: the Wi-Fi page's Scan softkey rescans (it did nothing; on the one page it searched Bluetooth), HOW keys removed (the details say why) | 2026-12-11 | built | apps/wireless/src/lib.rs | b7 | code | test apps/wireless/src/tests.rs:scan_rescans_networks_and_find_searches_devices |

## WM parity

What Windows Mobile 5 on the X51v and Dell's own utilities offered
(read 2026-12-11 from the X51v's ROM in `local/imgfs-a08`: the help
pages `bluetooth.htm` and `connect.htm`, Dell's TI `WLANUtility.exe`
and Wireless Manager's `wrlsmgr.exe`; the text kept in
`local/research/`, findings only here), every feature and piece of
information a row (the rule since 2026-10-16, repeated 2026-12-11).
Ours may show it better or in another place; it may never be missing.

| WM feature or information | WM's | Status | Code | Id | Level | Proof |
|---|---|---|---|---|---|---|
| Each radio switched on and off in one place, its state shown | Wireless Manager | built | apps/wireless/src/lib.rs | w1 | X51v | today-0244.txt:2481 "wi-fi: switched off by hand, kept true" |
| Wireless networks heard, with signal and security | Settings > Wi-Fi > Wireless Networks; Dell's Site list | built | apps/wireless/src/lib.rs | w2 | code | test apps/wireless/src/tests.rs::forget_on_a_saved_network_asks_the_os_and_drops_its_mark (shown) |
| A saved network joined by itself when heard | Wi-Fi's preferred networks | built | shell/today/src/oswifi.rs | w3 | X51v | today-0244.txt:2386 "wi-fi: up: joined at Some(207) ms, address (address) at 1629 ms" |
| Rescan for networks on demand (ours: the Scan softkey) | Dell's Rescan | built | apps/wireless/src/lib.rs | w4 | X51v | today-0014.txt:2666 "wi-fi: a scan heard 14 access points; the saved network heard: joining its strongest" |
| Connect to a network by tap (ours: JOIN; CONNECT after a disconnect) | Wireless Networks' tap-and-hold Connect | built | apps/wireless/src/lib.rs | w5 | X51v | today-0014.txt:1247 "wi-fi: up: joined at Some(339) ms, address (address) at 1495 ms" |
| Disconnect from the network joined (ours: DISCONNECT) | Wireless Manager's button; Dell's Turn Off | built | apps/wireless/src/lib.rs | w6 | X51v | today-0014.txt:1222 "wi-fi: left" |
| Remove a saved network's settings (ours: FORGET) | tap-and-hold Remove Settings | built | apps/wireless/src/lib.rs, shell/today/src/oswifi.rs | w7 | X51v | today-0014.txt:2933 "wi-fi: forgot (name) ( network.txt)" |
| Add a network by hand: its name, hidden or not, its key (ours: the list's last row, ADD: the name, a hidden switch, the password; the security found from its answer) | Add New; Network Key tab | built | apps/wireless/src/lib.rs, services/wifi-x51v/src/saved.rs, shell/today/src/oswifi.rs | w8 | code | test apps/wireless/src/tests.rs::a_network_added_by_hand_types_its_name_then_its_password_and_may_be_hidden (pen) |
| Authentication and encryption shown (ours: each network's lock read from its beacon and shown; chosen by hand only for a hidden network, its own row) | Network Key tab | built | apps/wireless/src/lib.rs | w9 | code | test apps/wireless/src/tests.rs::forget_on_a_saved_network_asks_the_os_and_drops_its_mark (shown) |
| 802.1x network access with an EAP type | 802.1x tab | blocked: owner 2026-10-30 R132 waited on TLS, which is built now (lib/tls); EAP-PEAP and EAP-TLS over it are not written, and no network here asks for them to prove it |  | w10 | missing |  |
| Which networks to reach (access points only, all, computer-to-computer) and a notice when new networks are heard (ours: access points only, since today's phones and PCs make access points, hotspots and Wi-Fi Direct, never computer-to-computer networks; the notice only while none is joined, for joinable networks not saved, each once a power-on, by name or a count, so it needs no switch) | Advanced | built | shell/core/src/radio_notice.rs, shell/core/src/lib.rs, shell/core/src/tests.rs | w11 | code | no test |
| The address by DHCP or set by hand: IP, subnet mask, gateway | Network Adapters > IP Address | built | apps/wireless/src/lib.rs, services/wifi/src/session.rs, services/wifi/src/manual.rs, services/net/src/dhcp.rs, shell/today/src/oswifi.rs | w12 | code | test apps/wireless/src/tests.rs::ip_settings_open_from_a_network_fill_from_the_os_check_and_save (typed) |
| Name servers set by hand (DNS, alternate DNS) | Network Adapters > Name Servers | built | apps/wireless/src/lib.rs, services/wifi/src/session.rs, services/wifi/src/manual.rs | w13 | code | test apps/wireless/src/tests.rs::ip_settings_open_from_a_network_fill_from_the_os_check_and_save (typed) |
| The address, mask, gateway, name servers, the radio's MAC and the access point's shown (ours: DETAILS) | Dell's Network Info | built | apps/wireless/src/lib.rs, shell/today/src/oswifi.rs | w14 | code | test apps/wireless/src/tests.rs::ping_starts_at_the_router_reads_the_address_and_shows_each_echo (shown) |
| The network's name, channel and transmit rate shown (ours: DETAILS; the mode is always infrastructure, ad hoc being its own row) | Dell's Config | built | apps/wireless/src/lib.rs, shell/today/src/oswifi.rs | w15 | code | test apps/wireless/src/tests.rs::ping_starts_at_the_router_reads_the_address_and_shows_each_echo (shown) |
| Signal quality as a bar and a word (ours: bars on each network, dBm and excellent to very weak in DETAILS) | Dell's Signal Quality | built | apps/wireless/src/lib.rs, shell/today/src/oswifi.rs | w16 | code | test apps/wireless/src/tests.rs::ping_starts_at_the_router_reads_the_address_and_shows_each_echo (shown) |
| Status in words (ours: the title's summary and the connection card: looking, joining, connected, disconnected, why not joined) | Dell's Status | built | apps/wireless/src/lib.rs | w17 | code | test apps/wireless/src/tests.rs::disconnect_and_check_are_one_tap_and_reached_by_both (pen) |
| Packets received and sent, errors (ours: DETAILS' traffic: sent, received, lost) | Dell's Receive and Transmit | built | apps/wireless/src/lib.rs, shell/today/src/oswifi.rs | w18 | code | test apps/wireless/src/tests.rs::ping_starts_at_the_router_reads_the_address_and_shows_each_echo (shown) |
| Renew the address (ours: DETAILS' RENEW) | Dell's Renew IP | built | services/net/src/dhcp.rs, services/wifi/src/session.rs, apps/wireless/src/lib.rs, shell/today/src/oswifi.rs | w19 | X51v | today-0014.txt:2788 "wi-fi: up: joined at Some(256) ms, address (address) at 29176 ms" |
| Ping an address, each reply's time shown (ours: DETAILS' PING, the router filled in) | Dell's Ping | built | services/net/src/ping.rs, apps/wireless/src/lib.rs, shell/today/src/oswifi.rs | w20 | X51v | today-0014.txt:2801 "wi-fi: the ping: [Ms(25), Ms(20), Ms(21), Ms(22)]" |
| Power save (on, off, auto) | Dell's Power | built | services/wifi/src/radio.rs, services/wifi/src/session.rs, shell/today/src/oswifi.rs, apps/wireless/src/lib.rs, apps/api/src/radio.rs | w21 | code | test apps/wireless/src/tests.rs::power_save_is_asked_on_opening_and_stepped_by_stylus_and_dpad (key, pen, shown) |
| Wi-Fi off on a low battery (ours: off at 5% off the dock, refused with its reason, back by itself when docked or at 10% if it was on) | Dell's driver | built | services/wifi/src/low.rs, shell/today/src/oswifi.rs, shell/today/src/image/power.rs, apps/wireless/src/lib.rs | w22 | code | test apps/wireless/src/tests.rs::a_switch_on_refused_for_the_battery_goes_back_and_says_why (pen) |
| Driver, firmware and EEPROM versions (ours: DETAILS' Wi-Fi chip row: the chip and the firmware's revision, read from the image the OS uploads, so it is what the chip runs; the driver is the OS's own, its version the OS build's; the EEPROM's version waits on which byte Dell reads for it) | Dell's About | built | shell/today/src/oswifi.rs, apps/wireless/src/lib.rs | w23 | code | test apps/wireless/src/tests.rs::ping_starts_at_the_router_reads_the_address_and_shows_each_echo (shown) |
| Bluetooth on and off | Bluetooth > Mode | built | apps/wireless/src/lib.rs | w24 | X51v | today-0274.txt:623 "bluetooth: powered down" |
| Visible to other devices (ours: only while pairing, two minutes, ADR-0033) | Bluetooth > Mode | blocked: owner 2026-10-18 ADR-0033 P3 A: only a phone or PC starts a pairing from its side, and their PIN pairing on the built-in radio is refused (keyboards, mice and headsets only, which this X51v finds itself); the secure dongle's, later |  | w25 | missing |  |
| Add a device: search, pick, passcode | Devices > Add new device | built | apps/wireless/src/lib.rs | w26 | X51v | today-0240.txt:1572 "bluetooth: Paired((device)) at 75316 ms" |
| A device's display name changed (ours: RENAME under the open paired device, typed in its row; kept with its bond in the sealed store) | the wizard's Display Name; Edit | built | apps/wireless/src/lib.rs, apps/api/src/radio.rs, shell/today/src/image/radios.rs | w27 | code | test apps/wireless/src/tests.rs::a_paired_device_is_renamed_through_the_os (typed) |
| Paired devices listed | Devices tab | built | apps/wireless/src/lib.rs | w28 | code | test apps/wireless/src/tests.rs::a_device_paired_afresh_over_its_own_bond_is_one_row (shown) |
| End a partnership (Delete) | tap-and-hold Delete | built | apps/wireless/src/lib.rs, shell/today/src/main.rs | w29 | X51v | today-0240.txt:1473 "bluetooth: a bond forgotten (not connected), the store to be sealed on the card again" |
| A device's services chosen (which profiles it is used for; ours: a switch for each service a device really offers this X51v, today a headset's buttons running the music, kept sealed with its bond, taking hold at once with no reconnect; a calls switch joins it with HFP. Claude's call: no Music switch, since a headset whose music is off has nothing left to do here until HFP) | Edit's services list | built | services/bt/src/bonds.rs, apps/wireless/src/lib.rs, apps/api/src/radio.rs, shell/today/src/image/radios.rs, shell/today/src/image/player.rs, services/bt-x51v/src/service.rs | w30 | code | test apps/wireless/src/tests.rs:a_headset_s_buttons_are_switched_off_and_on_through_the_os (pen) |
| Accept a partnership another device asks for, its passcode | Accept a Bluetooth partnership | blocked: owner 2026-10-18 ADR-0033 P3 A: the devices that ask are phones and PCs, whose PIN pairing on the built-in radio is refused (files and networking wait for the secure dongle); the stack's pairing already takes a caller's PIN when allowed |  | w31 | missing |  |
| A headset set up for the OS's sound | Set up a Bluetooth-enabled headset | built | apps/wireless/src/lib.rs, services/bt-x51v/src/lib.rs | w32 | X51v | today-0274.txt:323 "bluetooth: Streaming((device)) at 4958 ms" |
| A headset's own buttons run the music (ours: AVRCP's play, pause, next and previous given to the OS's player as a program button's words, Play and Pause by the player's own state so a headset that lost count changes nothing; the volume keys of one that keeps no volume step the OS's) | Widcomm's AVRCP to Windows Media Player | built | services/bt/src/avrcp.rs, services/bt-x51v/src/sink.rs, services/bt-x51v/src/service.rs, shell/today/src/image/player.rs, shell/today/src/main.rs | w33 | code | test services/bt/src/tests.rs::a_headset_s_buttons_are_the_player_s_acts |
| A hands-free device for calls (HFP, the microphone) | the same, hands-free | blocked: owner 2026-12-17 set aside at the stopping point; nothing technical blocks it now: nothing on the X51v uses a headset's microphone until voice notes (Notes w10) |  | w34 | missing |  |
| Receive beamed files (accept or decline) | Beam | blocked: owner 2026-10-18 ADR-0033 P3 and fix 6: the built-in radio's PIN pairing carries only HID, A2DP, AVRCP, HFP and HSP; files wait for the secure dongle |  | w35 | missing |  |
| Connect to a PC over Bluetooth (sync) | Connect to a PC via Bluetooth | blocked: owner 2026-10-18 ADR-0033 P3 and fix 6: no serial ports or networking on the built-in radio's PIN pairing; the dongle's, later |  | w36 | missing |  |
| A phone used as a modem | Bluetooth phone as modem | blocked: owner 2026-10-18 ADR-0033 P3 and fix 6: dial-up networking is RFCOMM serial, refused on the built-in radio; the dongle's, later |  | w37 | missing |  |
| Serial ports over Bluetooth | COM Ports tab | blocked: owner 2026-10-18 ADR-0033 P3 and fix 6: RFCOMM serial ports are refused on the built-in radio by the allowlist |  | w38 | missing |  |
| Bluetooth's state in the title bar (ours: the rune beside the speaker only while on, dim with nothing connected, in full ink with a dot each side once a device is; a guard test keeps every title its room) | BTTray | built | shell/core/src/lib.rs, shell/core/src/cards.rs, shell/core/src/tests.rs | w39 | code | no test |
