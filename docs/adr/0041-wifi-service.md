# ADR-0041: The Wi-Fi service: one owner of the ACX100, the link layer answering for us

- **Status:** **Decided: Claude's call (the owner's delegation
  2026-11-30)**: nothing here changes how anything looks, so it is a
  technical decision; the owner can reopen any rule.
- **Date:** 2026-12-09
- **Related:** ADR-0029 (the random source the keys need), ADR-0031
  (clocks and power states), ADR-0016 (processes and IPC), R652, R657,
  R658, R661; `docs/hw/acx100.md`.

## In plain words

Wi-Fi works on the X51v in a test image (`rp-wifistart`): the chip
starts, joins open, WPA2 and WPA3 networks, and pings. What's missing is
the part the rest of the OS uses: **the Wi-Fi service**, which owns the
chip, keeps the association up, and carries every packet between the
network stack (`rp-net`) and the air. This record fixes how it is built,
so that what the test image learned the hard way can't be lost again.

## The rules

- **R1. One owner of the ACX100.** Only the service touches the chip
  (its window, its rings, its commands and its interrupt line); everyone
  else sends and receives packets through the service.
- **R2. The link layer answers ARP itself, in every state** (R658's cause,
  R661). Broadcast and multicast frames are opened with the group key; an
  ARP request for our address is answered by the link layer (`rp-wifi`'s
  `Link::receive`) before the payload goes up, whatever the station is
  doing (idle, power save, a burst). The request still reaches the stack
  for its cache. Group frames reach the stack too (mDNS, IPv6 Neighbor
  Discovery).
- **R3. The receive ring is served from the chip's interrupt, and never
  left unread more than 100 ms** (`MAX_UNREAD_US`; R652: the firmware
  restarts itself after ~150 ms unread). The processor sleeps between
  interrupts (R657's naps), waking for the ring's deadline at the latest.
- **R4. Every frame is untrusted** (docs/security.md): every parse is
  bounds-checked; a frame failing any check is dropped and counted;
  nothing is ever answered on a check that failed (a forged or replayed
  frame is not answered, a frame unprotected on a sealed link is dropped).
- **R5. Pure machines, thin I/O.** The decisions (the link layer, the
  handshakes, the stack) are machines with no I/O, tested on the host; the
  service's thread only moves frames between them and the chip.
- **R6. Battery at least Windows Mobile's** (the owner 2026-12-09): power
  save follows the access point's TIM and DTIM; the service's idle draw
  is measured beside Windows Mobile's (R659) before it ships.

## Rule 0

Windows Mobile's stack answers ARP in TCP/IP, above the NDIS miniport,
and only while its receive path runs; Linux answers in the IP layer and
offloads ARP to firmware in suspend. Both rely on every receive path
delivering group frames up; our own test image showed what happens when
one doesn't (R658: the gateway's entry for us expired and every reply
was lost while the radio was fine). Ours answers in the link layer, next
to the key that opened the frame, so every path answers by construction,
and a host test holds it. The ring's deadline is a number the service
computes (`Link::due_us`), not a polling interval someone can raise.

## Steps

- **S1. The link layer** (`services/wifi`, `rp-wifi`): frames opened and
  sealed (open or CCMP; pairwise and group keys; the group rekey), ARP
  answered for our address, payloads to the stack, the ring's deadline,
  the counts; host-tested, including R661's test (the gateway's broadcast
  request mid-idle answered). **Built 2026-12-09.**
- **S2.** `rp-wifistart` receives through `rp-wifi`'s `Link` on the X51v
  (its power-save, burst and idle steps), proving S1 on the device.
- **S3.** The service's thread in the kernel: the chip's interrupt, the
  ring, the join and its handshakes, DHCP, the stack's sockets.
- **S4.** Winsock in the CE Personality over S3's sockets.
