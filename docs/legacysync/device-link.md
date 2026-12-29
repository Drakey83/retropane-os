# The LegacySync session on the USB link

ADR-0028 milestone 4. Status: **accepted 2026-10-15**: K1 B, K2 encrypted (Noise XX
then KK), K3 kept across resets (in the built-in flash at the end state, on the card
as the SD-stage stand-in), K4 as described, with the review points worked in (named
Noise patterns, the RNG dependency, a signed partnership list, the email scope,
transport-agnostic framing). **Built 2026-12-25, host-tested, used by nothing yet:**
the frames, the Noise `XX` and `KK` handshakes with the sealed session, the pairing
code and the sealed list of allowed PCs (`lib/devlink`, order of work steps 1 and
2). Nothing is sent to the Axim until the decision is go.

## In plain words

LegacySync on the PC and RetroPane on the Axim need a private, trusted
conversation over the Dell cable: "here is Toy Golf, may I install it?",
later "what time is it", "copy this file", "back up". Today the cable
carries the **developer loader**, which runs anything it's sent and never
ships to users. LegacySync needs its own channel that:

- exists in the OS proper, with or without the loader,
- only talks to a PC the user approved on the device (a partnership,
  ADR-0028 L5), with a code shown on both screens the first time,
- can't be read or faked by anything else on the cable,
- asks the user on the device before anything is installed or exposed.

## What is already there

- The X51v is a USB 1.1 composite device: CDC-ACM serial (the loader's
  link) + mass storage (the card as a drive), built-in Windows drivers,
  ~1 MB/s (ADR-0012, ADR-0014).
- The loader's frames: `RPL1` (run an image), `RPF1` (write a file),
  `RPC1` (a command), each magic + length + CRC-32 (`boot/loadproto`).
- ADR-0017 (proposed, deferred to release) designs the loader's pairing:
  a PC key accepted by a tap on the device, kept in RAM only, HMAC-SHA256
  on every frame. `rp-crypto` has SHA-256, HMAC-SHA256 and a constant-time
  compare.
- No hardware random number generator is documented for the PXA27x
  (ADR-0017); docs/security.md requires one, seeded from hardware noise,
  before any key is made on the device.

## Decisions for the user

### K1. Which USB function carries it

| | A: the loader's serial port, new magic `RPS1` | **B: its own USB interface, driverless WinUSB (recommended)** |
|---|---|---|
| How | Same CDC-ACM COM port; frames starting `RPS1` go to the LegacySync service | A third interface in the composite device: one bulk IN + bulk OUT pair, vendor class, with the Microsoft OS 2.0 descriptors that make Windows 8.1+ bind its built-in WinUSB driver (no INF, no driver install) |
| In release images | The serial port must stay for LegacySync, so "the loader never ships" means a serial port that is LegacySync-only | No serial port at all; the loader's CDC interface simply isn't in release images |
| PC side | COM port numbers change, other programs can open the port | LegacySync opens the device by its USB IDs; no COM port to confuse anyone |
| Mac/Linux later | Works (serial) | Works (libusb) |
| Work | None on the device's USB side | Descriptor work in `drivers/pxa-udc` (the UDC has endpoints to spare: 5 of 23 used); an emulator model of the new interface (docs/hw/emulator.md rule) |

Development path either way: the PC and device code are built over the
loader's serial port first (magic `RPS1`, a test image answering) and
moved to B's interface later without changing the protocol. That only
works if the protocol is **transport-agnostic from the first line**, so
the serial phase can't bake in assumptions:

- **The codec sees bytes, not reads or packets.** It is a `no_std` crate
  fed arbitrary byte slices (`push(&[u8])`) that hands out whole frames;
  it never assumes one read is one frame, as a serial port can split or
  join anything.
- **No meaning in packet boundaries.** A frame ends where its length
  field says, never at a short USB packet or a zero-length packet; a
  frame may span many bulk packets and a packet may hold the end of one
  frame and the start of the next.
- **No meaning in serial line behaviour** either: no line endings, no
  timeouts as delimiters, no reliance on the port being opened or closed
  (ADR-0012: on this hardware the PC doesn't even see the device leave).
- **Session state lives above the transport.** A cable pull or a
  transport swap ends the session the same way (keys forgotten, the PC
  reconnects); the install's resume-by-offset sits in the messages, not in
  the link.
- **Guard test:** the codec's tests feed the same frame stream split at
  every byte boundary, merged into one slice, and cut into 64-byte
  "packets", and must produce identical frames each way.

### K2. Protection on the wire

| | Authenticated only | **Authenticated and encrypted (recommended)** |
|---|---|---|
| What | HMAC-SHA256 tag on every frame (as ADR-0017) | ChaCha20-Poly1305 on every frame after an X25519 handshake |
| Stops | Faked or replayed frames from another PC or program | The same, plus anyone reading the cable (a USB sniffer, a hostile hub) learning contacts, backups or files |
| Pairing | The PC's key crosses the cable in the clear once: someone recording that moment can impersonate the PC forever | Keys never cross the cable; a 6-digit code on both screens defeats a man in the middle |
| Cost on the device | SHA-256: Windows Mobile's own reaches ~9 MB/s on the X51v | ChaCha20 is faster than SHA-256 on ARM; both far above the cable's ~1 MB/s |
| Work | Done in `rp-crypto` | X25519 and ChaCha20-Poly1305 added to `rp-crypto`, constant-time, against published test vectors |

Noise is a framework, not one handshake, so the patterns are named (the
security properties differ by pattern):

| When | Protocol name | Why this pattern |
|---|---|---|
| First connection (pairing) | `Noise_XX_25519_ChaChaPoly_SHA256` | Mutual authentication with **no prior shared secret**: each side sends its long-term public key, encrypted, during the handshake. On its own that is trust-on-first-use; the 6-digit code closes the gap: both screens show a code taken from the handshake hash, which a man in the middle can't make match on both ends (one guess in a million per attempt; the device allows 3 failed pairings, then waits a minute) |
| Every later connection | `Noise_KK_25519_ChaChaPoly_SHA256` | Both long-term keys already known from pairing: mutual authentication from the first message, no code, no tap. A PC whose key isn't in the partnership list can't complete it |

Both: fresh ephemeral keys every session, so recording traffic and later
stealing a long-term key doesn't reveal past sessions (forward secrecy);
the Noise prologue carries `RPS1` and the protocol version, so a
downgrade or a frame from another protocol fails the handshake.

**The code (the pick A, 2026-12-25; `lib/devlink/src/pairing.rs`).** As
first written here (20 bits of the handshake hash) it didn't hold: a man in
the middle could try keys offline until both codes matched, about a million
tries, seconds on a PC. Now, inside the open `XX` session and with the same
screens:

1. The device sends a promise: SHA-256 over a label, the handshake hash
   and its fresh 32-byte random number.
2. The PC sends its own random number.
3. The device sends its number; the PC checks it against the promise and
   ends the session, showing nothing, if it differs.

The code is SHA-256 over another label, the handshake hash and both
numbers, its first 64 bits modulo 1,000,000, shown as `418 207`. Whoever
is in the middle is bound before learning the number that decides the
code, so each attempt is one guess in a million. The construction is
Bluetooth's numeric comparison (analyzed by Lindell, CT-RSA 2009) after
Vaudenay's short authenticated strings (CRYPTO 2005), bound to the Noise
handshake hash. A pairing counts against the three tries as it begins, so
one broken off early costs a try too. Host-tested: a changed number, a
promise from another session, and two sessions with somebody between them.

Revoking a partnership (Settings) removes the PC's key, so its next `KK`
fails and it must pair again through `XX`.

### K2's dependency: the device's random number source (schedule risk)

Checked 2026-10-15 on `main` (49061cb): **there is no RNG.** No code
gathers entropy, docs/security.md principle 4 only requires one, and the
ROADMAP has no item for it. Every key in K2 (the ephemeral keys each
session, the device's long-term key at pairing) needs it, and the PC's
randomness can't stand in: the device's half of each handshake must be
unguessable to a hostile PC.

So it is now **a ROADMAP item in its own right, ahead of the LegacySync
link**, with its own design (sources on this hardware to measure: jitter
between independent clocks (the CPU cycle counter, the 3.25 MHz OS timer,
the 32.768 kHz RTC oscillator), touch and battery ADC noise,
audio ADC noise from the WM8750; a seeded ChaCha20-based generator,
reseeded, refusing to hand out keys until enough entropy is in). The
link's device side does not start before it exists; the PC side, the
frame codec and the crypto primitives (X25519, ChaCha20-Poly1305) can.

### K3. Where the device keeps partnerships

ADR-0017 keeps the loader's key in RAM only (re-approve each boot). A
partnership should survive a reset (ActiveSync's did). What it stores is
the **PC's public key** and the permissions given, never a secret, so
being readable is fine; being *writable* by a PC is not (a PC with write
access to the drive could add itself).

**Designed for the flash-installed OS first** (the end state: RetroPane
installed to the built-in flash, DESIGN G6 and §10c; the SD-card stage is
the road there). The flash-installed design is the target, and the
SD-card stage gets a stand-in with the same file format and code:

| | **Target: the flash-installed OS** | Stand-in: the SD-card stage |
|---|---|---|
| Where the list lives | RetroPane's own system store in the built-in flash (DiskOnChip G3 on the X51v, StrataFlash on the X50v), outside the Dell bootloader region, which is never written | A partnership file in RetroPane's folder on the card |
| Reachable from the PC? | **No**: only the cards are ever offered as USB drives, never the system store, so no PC can add itself | Only through the drive, and the drive's write guard (`rp_fat::Guard`, ADR-0014, which already protects the boot files) refuses writes to it |
| Someone holding the hardware | Needs the whole device and tools to read its flash | Can take the card out and edit it |
| Survives reset | Yes | Yes |

RAM only (ADR-0017's loader model: tap Allow every boot) was considered
and set aside: ActiveSync's partnerships survived resets, and the flash
store makes keeping them safe.

**Sealing the partnership list** (the review; the pick A, 2026-12-25; `lib/devlink/src/partners.rs`): the device seals the
list with an HMAC-SHA256 tag whenever it writes it (it is the only reader, so a signature others could check would add
nothing), and checks it at boot. The sealing key is made from the device's own secret and its Wi-Fi address, so a card moved
to another Axim opens nothing even with the secret on it. An older copy of the file put back whole is genuine to the seal:
only the store (the drive's write guard, the OS's own flash) stops that; a list that fails is treated as empty (every PC
pairs again) and the user is told. How much that protects depends on **where the signing key lives**:

| Where the key lives | What signing stops |
|---|---|
| **Target:** the flash system store, with the list | Corruption, and any edit by something without the whole device and a flash reader. With the list out of the PC's reach as well, this closes the gap the review raised |
| Stand-in: on the card, beside the list | Corruption, and edits by anything that doesn't read the key. **Not** someone with the card: the key is on the same card, so they can re-sign their edit. That is circular, and the note doesn't claim otherwise |
| Optional at either stage: derived from a lock-screen PIN (if RetroPane gets a lock screen and the user sets one) through a slow password hash | Edits even by someone with the whole device. The list can't be checked until the PIN is entered, so LegacySync pairs only after unlock |

The code and file format are the same at both stages; only the store
underneath changes. The device's long-term Noise key and the RNG's seed
follow the same rule: the flash store is their home, and the card is
their stand-in until the flash driver exists. Until the RNG exists the
key is made fresh each boot (every boot re-pairs).

### K4. What the user sees on the device

| Moment | Device shows |
|---|---|
| A new PC connects | "Allow this computer? Code 418 207" (same code on the PC), Allow / Deny on the touch screen; 30 s without an answer is Deny |
| After Allow | The permissions the PC asked for, each switchable: Install programs, Files, Sync, Time, Backup, Internet pass-through (off) |
| An install arrives | "Install Toy Golf (Fathammer, 22.8 MB) from LegacySync?", plus any notes from the plan (e.g. "made for Windows CE 4.x") |
| Settings | Partnerships: each PC's name, last seen, its permissions, Remove |

No hardware button gets a new job (the rule): all on the touch screen.

## Legacy programs never meet the security (the rule, 2026-10-15)

The point of LegacySync is that old programs work. So the protection in
K2 and K3 sits **only between LegacySync and RetroPane**, two programs we
write; it is never asked of old software:

```
old setup.exe / RAPI tool  --(ActiveSync's own 2005 interfaces, unchanged)-->  LegacySync on the PC
LegacySync on the PC       --(K1-K3: paired, encrypted)---------------------->  RetroPane
```

- An old installer sees exactly what it saw in 2005: the registry keys,
  `CeAppMgr.exe` with its INI, later `rapi.dll` with its old calls. It
  never needs modern crypto, signing, a new SDK or any update.
- Old CABs are not held to modern rules: unsigned CABs install (Windows
  Mobile's own signing is not required), a CAB whose script names an
  older Windows CE gets a note, not a refusal (GeoRally, Stuntcar), and
  old encodings and INI quirks are accepted.
- **What is refused, and why, is kept short**, and each refusal says what
  happened in plain words and goes into the log:
  - *Damaged*: a CAB that fails its own checksums or whose script points
    at files it doesn't contain. Installing it would install garbage.
  - *Dangerous*: a file path climbing out of its folder (`..\..\Windows`).
    No real CAB seen does this; it only shows up in attacks.
  - *Not understood yet*: a `_setup.xml` feature or a compression type we
    haven't met (LZX). This is a gap in RetroPane, not the program's
    fault. It is reported as "not supported yet" with the program's name
    in the log, so it gets added, rather than half-installed.
- Every real program that is refused is a bug report against RetroPane.
  The parsers have already been loosened once for real data (CityTime's
  registry key holds quotes), and that is the rule going forward: real
  programs win, as long as the device stays safe.

## Scope: what "ActiveSync's jobs" covers, and email

The K4 permissions (Install, Files, Sync, Time, Backup, Internet) cover
what **desktop** ActiveSync did over the cable. Email needs separating,
because two different things were both called ActiveSync:

| | Desktop ActiveSync's email | Exchange push email ("Direct Push", Exchange ActiveSync) |
|---|---|---|
| What it was | Outlook's Inbox copied to Pocket Inbox while docked | The device talking **directly to the Exchange server** over Wi-Fi or GPRS, mail pushed as it arrived; desktop ActiveSync was only used to set it up |
| Runs on | The PC, over the cable | The device, over the network |
| In this plan | Covered: ADR-0028 L4 (the device's own mail, plus an optional copy of Outlook folders by LegacySync) | **Not LegacySync's job.** It belongs to the device's mail app (ROADMAP Phase 8, "Messaging") |

So the claim is narrowed: **LegacySync does desktop ActiveSync's jobs.**
Exchange push mail is a device feature and is **not in scope here**.
Whether RetroPane's mail app speaks the Exchange ActiveSync protocol is
an open Phase 8 decision for the user. Microsoft 365 and many company
servers still offer it, and it is a large piece of work (its own binary
XML, server policies, remote wipe) next to IMAP/SMTP. The same goes for
ActiveSync-protocol contacts and calendar; L4's CardDAV/CalDAV route
covers Google, iCloud and Nextcloud.

## The frames

Every frame, both directions:

| Bytes | Field |
|---|---|
| 4 | `RPS1` |
| 1 | kind: 1 handshake, 2 message |
| 1 | flags: bit 0 = payload is LZ4-compressed (messages only) |
| 2 | 0 (reserved, must be 0) |
| 4 | payload length (≤ 64 KiB + 16), little-endian |
| n | payload: a Noise handshake message, or an encrypted message whose AEAD covers the 12 header bytes and uses a per-direction counter as nonce (a replayed, reordered or dropped frame fails) |

A frame that fails any check ends the session (the device forgets the
session keys and shows nothing new); the PC reconnects. Bytes before
`RPS1` are skipped, as the loader does.

Messages (inside the encryption): a 2-byte type, a 4-byte request id, then
fields; each request gets one reply with the same id. First set:

| Message | Fields | Permission |
|---|---|---|
| `hello` | protocol version, device name, OS version reported (5.1), processor (2577), platform (`PocketPC`), free space per store | any partner |
| `time.set` | UTC time, PC's time zone | Time |
| `install.offer` | app, provider, size, SHA-256 of the CAB, the plan's notes | Install |
| `install.answer` (device) | accepted / declined (the user's tap) | |
| `file.chunk` | offset, bytes (≤ 32 KiB), optionally LZ4 | Install, Files |
| `install.done` | | Install |
| `install.result` (device) | installed / refused + why | |

Install flow: offer, the user taps Accept on the device, the CAB arrives
in chunks into a staging area (resumable after a cable pull by offset),
the device checks its SHA-256 and the whole CAB
(`rp-cab`, `rp-ce-setup`, the same parsers LegacySync used) **before**
installing anything, installs, reports. Nothing is installed from a
partial or unverified CAB.

Where things go is designed for the flash-installed OS: the staging area
and the installed program live in the built-in flash's store by default,
with the card as the choice Windows Mobile offered ("Install to: Main
memory / Storage card"); in the SD-card stage both are on the card. The
speed that matters is measured there: once the cable's ~1 MB/s is no
longer the limit, the DiskOnChip's write speed and the parsers' streaming
(no CAB held in RAM, ADR-0005) decide the install time, so both are
measured on the device before the install path is tuned.

**Compression**: measured on the seven real CABs (zlib level 1, 32 KiB
chunks, as a stand-in for LZ4): apps shrink to 49-54%, games only to
85-98% (their data is already compressed). So the flag is per chunk, set
only when it saves at least an eighth; LZ4 because the device already has
a fast safe decoder (`rp-lz4`). At ~1 MB/s, Toy Golf takes ~23 s either
way; Dell's Diagnostic CAB halves.

## Beside the developer loader

- The loader never sees LegacySync frames and LegacySync never sees the
  loader's: separate interfaces (K1 B), or separate magics on the
  development serial port (K1 A / the development path).
- Release images have no loader (docs/security.md, ADR-0017), so nothing
  that runs unpaired code exists there; LegacySync's session is the only
  PC channel besides the consented drive.
- The loader's own pairing (ADR-0017) stays separate: a developer
  approving their PC for the loader doesn't make it a LegacySync partner,
  and the reverse.

## Security summary

- **Outside input**: every frame from the PC is hostile until checked:
  length capped before reading, reserved bits zero, AEAD verified before
  parsing the payload, message fields bounded; CABs parsed by the
  fuzz-tested `rp-cab` and `rp-ce-setup`.
- **Exposes**: nothing until the user allows a PC on the device; then
  only the features they switched on, revocable in Settings.
- **Listens**: the USB interface only while a cable is in, and only the
  handshake until paired. Nothing on any network.
- **Privilege**: the session service is an unprivileged process; installs
  run through the CE personality's installer with the app's sandbox.
- **Depends on**: the device RNG (security.md principle 4) before keys are
  made; X25519 and ChaCha20-Poly1305 in `rp-crypto`.

## Order of work (accepted 2026-10-15)

0. **The device RNG** (its own design and ROADMAP item; K2's dependency
   above). Gates every step that makes a key on the device.
1. `rp-crypto`: X25519, ChaCha20-Poly1305 (vectors, constant time), and
   HMAC for the partnership list.
2. The frame codec (bytes in, frames out; the split/merge/packet guard
   test from K1) and the Noise `XX`/`KK` handshakes as a shared `no_std`
   crate, host tested with hostile frames (as `rp-loadproto` is).
3. PC side in LegacySync; device side in a test image over the
   development serial port, once step 0 exists; emulator test end to end.
4. The vendor interface (K1 B) in `drivers/pxa-udc` and the emulator.
5. Device runs only when the decision is go.

Steps 1 and 2, and the PC side of 3, don't need the RNG and can go first.
