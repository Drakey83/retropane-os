# ADR-0041: The Wi-Fi service: one owner of the ACX100, the link layer answering for us

- **Status:** **Accepted: Claude's call (the owner's delegation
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

The next four (2026-12-25, R935, R942: "says connected but reaches
nothing"; Claude's calls, the owner's delegation 2026-11-30) are for a link
that is dead while everything still says it is up:

- **R7. The group key's renewal is answered.** Access points renew it
  (commonly each hour) and send away a station that doesn't answer. The
  4-way handshake is kept once the link is up; a renewal counts only
  sealed by the pairwise key, its MIC and replay counter checked first;
  the old group key opens frames still under its ID until the new one is
  in use.
- **R8. The chip's own restart is carried on from.** Its firmware
  restarts itself when its ring goes unread some 150 ms and then neither
  sends nor receives. `Radio::restarted` sees it; `Radio::reload` loads it
  again under the association (the keys, packet numbers and address are the
  host's), with no handshake (wifistart-85..90).
- **R9. A silent access point is noticed.** Nothing heard for 2 s (some 20
  beacons): it is asked (a null-data frame, acknowledged by its hardware),
  six times 250 ms apart; none acknowledged is `Down::Lost`, and the
  network is looked for at once. Frames of ours that are never acknowledged
  for 10 s end the same way, though its beacons still come.
- **R10. A bring-up that fails keeps the window.** The chip is powered off
  and on and tried again (three times at most), and so is one whose whole
  scan heard no frame at all, instead of being lost until the OS restarts.

Rule 0: the textbook way is to take the interface down and join again:
a new handshake, a new address request and every open connection lost. Ours
keeps the association over a restart, so a download goes on, and asks a
silent access point itself instead of trusting an event from the firmware.

R888 (2026-12-25, Claude's call, the owner's delegation 2026-11-30):

- **R11. Each network keeps its own address of ours, and we ask for the one
  it gave.** A random station address each start made us a stranger to the
  router every time: a new lease, found free first (1.4 to 5.1 s of a join
  in today's logs). `RetroPane/wifi/last.bin` keeps, for the last eight
  networks, a tag of the name (never the name), our random address there,
  the one we were given and the channel; written only when one changed,
  removed with FORGET. No two networks see the same address, so nothing
  follows the owner from one to another. An address asked for and not
  answered costs 1 s at most before any is asked for. To be shown on the
  X51v: `rp-radios` step 4 times both ways.

Rule 0: phones do keep an address a network (a finding), and ask for the
last lease; ours does it in 128 bytes with the names left out, and waits
1 s, not the RFC's doubling 3, when the router keeps silent.

R888 (2026-12-25, Claude's call, the owner's delegation 2026-11-30), from
night-radios-0001 on the X51v:

- **R12. A join that failed for a reason that passes is made again at once,
  not after 5 s and a scan.** Two such reasons, three tries between them
  (then the rest and the scan as before): *refused for now* (status 30: the
  access point still holds our last association under protected management
  frames, as after a reset or a silence with no goodbye) is asked again
  when its Timeout Interval element says, 1 s if it names none and 10 s at
  most; *no answer at all* (to the join's frames, or to the chip's own
  JOIN) starts the chip again first (0.36 s), since the network was heard a
  moment before and the firmware is known to fall silent (R652; two of
  eight joins that night). A wrong password and every other refusal stay
  as they were.

Rule 0: 802.11 names the comeback time and leaves the rest to the station;
ours also suspects its own chip first, which no standard says, because it
was the chip both times it was seen here.

- **R13. The receive ring is flushed before a channel change or a JOIN.**
  Frames of the channel being left are given back unread and the chip
  takes its descriptors again before it is commanded: with the ring part
  full ENABLE_RX silences the firmware (acx100.md: 7 of 9; none flushed
  first). A join also sets its channel's receiver and transmitter before
  JOIN, since a chip just started again sends nothing on JOIN alone.

Rule 0: Windows Mobile's interrupt keeps its ring near empty, so it never
met this; ours, polled, empties it exactly when it matters, for a few
register reads.

- **R14. Wi-Fi is quiet for a Bluetooth search's slices.** Asked by the
  search (ADR-0033), a joined Wi-Fi tells the access point it dozes, by the
  power save frame it already has, and holds its own sends until the slice
  is over: a data frame says "awake". The search waits 200 ms at most for
  it.

Rule 0: the usual ways are to let the search take the air (5 s with no
answer, measured) or a wire between the two chips, which can't make the air
carry both; ours has the access point keep what would be lost, and lost
none of it on the X51v (night-radios-rp-radios-5).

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
  (its power-save step; the emulator's over-the-air run goes through it
  too). **Proven on the X51v 2026-12-09** (wifistart-128, WPA3): 10 of 10
  pings in each of the five power-save phases, the gateway's ARP request
  answered by the link.
- **S3a. The session** (`rp_wifi::session::Session`): one association
  from the join to an address as one machine with no I/O: the join
  (open, WPA2's PSK, WPA3's SAE), the 4-way handshake (a lost message 4
  answered when message 3 comes again), DHCP over the link, the address
  announced, then the link; every ending named (`Down`). Host-tested end
  to end against `rp_wlan`'s access point side: open, WPA2 and WPA3 (SAE
  with hash-to-element, the IGTK handed out). **Built 2026-12-09.**
- **S3b. The air and the board.** `rp_wifi::radio::serve` gives the
  session every finished send, the receive ring drained (at most 32
  frames a call, the rest at once after) and the clock, handing payloads
  and events on in order; pure over an `Air` trait and host-tested.
  `Radio` is the ACX100 as that air with `rp-wifistart`'s proven
  bring-up (nothing in it is the X51v's). The X51v's wiring is
  `rp-wifi-x51v` (as `rp-audio-x51v` is audio's): its pins, the card's
  firmware and network files, ADR-0029's generator, and the secret each
  network needs (WPA3's SAE commit when offered, else WPA2's PSK, open;
  WEP and WPA refused). `rp-wifinet` is the service alone: the chip up,
  the network heard, joined, keyed and addressed by the session, the
  gateway pinged, then 10 s idle served from GPIO107 (`emu-wifinet`
  passes). **Built and proven on the X51v 2026-12-09** (wifinet-1, the
  owner's network): WPA3 by SAE joined in 150 ms, an address at 511 ms,
  10 of 10 pings of 600 bytes, then 10 s idle with the processor asleep
  98.1% and the ring never unread past 21 ms, no chip error. WPA3's management
  frames once keyed (**built 2026-12-09**): a protected deauthentication
  is opened by the pairwise key and obeyed, a broadcast one only with
  BIP's check, a forged one ignored; an unprotected one to us is answered
  with an SA Query sealed by the pairwise key, asked again every 201 ms,
  and stands only if no sealed answer comes in 1 s (802.11's timeouts);
  the network's own SA Query is answered. wpa_supplicant queries only for
  reasons 6 and 7; ours queries for every one, so a forged reason never
  takes the station off its network. An open or WPA2 session still ends
  on any. Host-tested (four session tests). Leaving is `Session::leave`: a deauthentication,
  sealed under PMF. **WPA2 proven on the X51v 2026-12-09** (wifinet-7, the
  owner's mixed WPA2/WPA3 network): after WPA3, left and joined again by
  WPA2 in 38 ms, an address at 170 ms. Without the sealed leave the router
  refused the second join with status 30 (try later: its SA Query to the
  old association), wifinet-6.
- **S3c.** The stack's sockets over the session: `rp_net::stack::Stack`
  (TCP connections, a DNS lookup retried and moved to the second server,
  ICMP echo answered but never to a broadcast, the next hop found by ARP
  before a packet leaves its socket, ARP learned only from answers to us;
  host-tested, **built 2026-12-09**). In `rp-wifinet` the stack rides
  every serve pass (payloads in, its packets out through the session) and
  step 7 looks a name up and reads the gateway's web page over TCP; the
  emulator's access point answers both (`emu-wifinet` passed
  2026-12-09). The stack lives in a `static` built at compile time, so its
  sockets' 13 KiB never pass through the stack. **Proven on the X51v
  2026-12-09** (wifinet-2 to -5, the owner's network): example.com looked
  up through the router in 63 to 103 ms, the router's page read over our
  TCP (345 bytes, its 301), 10 of 10 pings, 98% asleep while idle; the
  deepest stack 11.5 of 16 KiB once the session, the stack's calls and
  step 7 kept their own frames (12.8 KiB before). Then the shell (the Today image) carrying the Weather app's
  requests over Wi-Fi as it does over the dock's relay today (HTTPS waits
  on TLS, the owner's sheet item 10).
- **S4.** Winsock in the CE Personality over S3's sockets.
