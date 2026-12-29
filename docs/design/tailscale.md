# Away from home: Tailscale

2026-12-25 (films decoded on the PC and streamed to the X51v). The order of
2026-10-17 stands ([apps-and-packs.md](apps-and-packs.md) §7c): way A until
way C exists.

The same day the user asked for more (R1145): Tailscale turned on and off
from LegacySync on the PC and from LegacySync on the X51v, there for
**all** its internet traffic, and if possible no Tailscale app on the PC at
all.

**Decided 2026-12-25:**

: **P1**, LegacySync has its own node, no Tailscale app needed; and the
  X51v may also go out at any machine on the tailnet that offers itself as
  an exit node, one running Tailscale's own app included. (That reading of
  the words was put to the user; a correction changes this.)
- "2. B": **X2**, the X51v is a real device on the tailnet. Not X1 first.

- "3. A": **D1**, a tunnel that drops stops everything and says so, with a
  button on the message.
- "4. C": a plain on and off switch, and an **"Automatic away from home"**
  setting that starts off.
- The Go tools are on the PC with the yes
  (1.27.5, in the folder, not on the PATH).

**Still the user's:** signing in to the tailnet. Nothing is signed in to or
turned on without the user. The looks are picked (below). Tailscale is not
asked anything (2026-12-25, relayed by the tracking session).

## The switches' looks (the pick)

The PC's, each on LegacySync's own page in both looks
(`tools/mockups/vpn_window.py`): [on](mockups/r1145/pc-on.png),
[off](mockups/r1145/pc-off.png). A, a page of its own; B, a key on the first
page's toolbar; C, a part of Settings.

**The user picked B for the PC (2026-12-25)**, with two changes: the shield
is lit when it is on and gray when it is off, and sign-in and the status
details are in Settings: [the pick](mockups/r1145/pc-picked.png). The user
picked A for the X51v, the route, with its line's ends rounded,
which the drawing did not
have.

The X51v's, on the page the user picked for its app (R940), on, off and dropped
(`xtask/src/vpn_mockups.rs`, `RP_PREVIEW_ONLY=r1145 cargo xtask ui-preview`): [A,
the route](mockups/r1145/axim-a.png), [B, the key](mockups/r1145/axim-b.png), [C,
on the first page](mockups/r1145/axim-c.png). In C the ways out and "Automatic
away from home" are one tap further. The user picked A; the lit line is one
stored picture (18 KB, drawn in one go), the same on [LegacySync's first
page](mockups/r940/a-link.png). When the tunnel drops the page says PC NOT FOUND
and "Internet is blocked"; the line "No way out" was dropped (2026-12-25), and the
page's other words for it were made plain with it: "Internet goes through your
PC", GOES THROUGH.

## LegacySync's node, tried (2026-12-25)

`pc/legacysync/node`, on this PC only: two nodes made with `tsnet` v1.106.8,
Tailscale's own stand-in for its servers and relay, and a stand-in for the
internet. No account, no outside server.

| Asked | Found |
|---|---|
| Does the X51v's TCP leave through LegacySync's node? | Yes, by the library's public hook; 16 MB there and back, every byte the same (0.5 s and 2.4 s in two runs, inside one busy PC: not a speed to expect) |
| UDP? | Yes, by a hook Tailscale calls unstable: the version stays pinned |
| Can the X51v reach the home network or this PC's own programs through it? | No: private, link-local, loopback and tailnet addresses are refused (tested). LegacySync itself is reached at the node's own address |
| Does anything leave the X51v outside the tunnel? | Not in the test: its own dialer was never called |
| Size | 22.9 MB; 20.6 MB with parts left out (that one builds, but its test doesn't compile, so it is untested). LegacySync's window is under 2 MB, so this is its largest part by far |
| Does it send anything to Tailscale by itself? | It would send its own log of connections; switched off here |

**Not tried:** Tailscale's real servers, a real X51v, a PC asleep, IPv6.

**What it is made of:** 36 Go modules, all under licenses that allow it with
their notices kept: BSD (20), MIT (9), Apache 2.0 (6), ISC (1). They are
listed with their versions in `go.mod`; those in the program are alexbrainman/sspi, coder/websocket, creachadair/msync, dblohm7/wingoes, filippo.io/edwards25519, fxamacker/cbor/v2, gaissmai/bart, go-json-experiment/json, go4.org/mem, go4.org/netipx, golang.org/x/crypto, golang.org/x/exp, golang.org/x/net, golang.org/x/oauth2, golang.org/x/sync, golang.org/x/sys, golang.org/x/term, golang.org/x/text, golang.org/x/time, golang.zx2c4.com/wintun, golang.zx2c4.com/wireguard/windows, golang/groupcache, google/btree, gvisor.dev/gvisor, hdevalence/ed25519consensus, huin/goupnp, klauspost/compress, mitchellh/go-ps, pires/go-proxyproto, tailscale.com, tailscale/certstore, tailscale/go-winio, tailscale/hujson, tailscale/web-client-prebuilt, tailscale/wireguard-go, x448/float16.

## The question to Tailscale (NOT TO BE SENT)

2026-12-25. Nobody sends this, and the user isn't asked again. Kept only as
the record of what was open.

> Subject: May an open-source client of our own use a tailnet?
>
> We write an open-source operating system, in Rust, for a handheld from
> 2005 with 64 MB of memory. Your own clients and tsnet can't run on it, so
> we would like to write a small client for it, working from your published
> BSD-licensed code and keeping your notices.
>
> 1. May such a client connect to your hosted control servers and relays,
>    with each user signing in to their own tailnet in the usual way?
> 2. May it use one of the tailnet's exit nodes?
> 3. How should it identify itself to your servers, and is there anything it
>    must or must not do (how often it connects, how it uses the relays)?
> 4. We would say "works with Tailscale" and that we are not affiliated with
>    you. Is that wording all right?
>
> We would test against Headscale until you answer.

## The choices (for the user)

### What was found (2026-12-25, at the source)

| Question | Answer | How sure |
|---|---|---|
| Can LegacySync be on the tailnet with no Tailscale app? | Yes: `tsnet`, Tailscale's own Go library for putting a node inside a program | their code and documents; not run by us |
| Can that node pass the X51v's traffic to the internet (an exit node)? | **Not by itself**: Tailscale's own test (`TestDialThroughExitNode`) says a `tsnet` node refuses it. Its public hook hands each TCP connection to our program, which dials it; UDP needs a hook they call unstable, so the version stays pinned. (This row first said yes, from one setting in their code: wrong, corrected the same day) | their code and test; our trial below |
| Can it open the public Funnel address itself? | Yes: `ListenFunnel`, on 443, 8443 or 10000 | their code; not run |
| Their Rust library instead? | Not yet: exit nodes, Funnel and more are on its "unsupported" list, and it is marked work in progress | its page |
| May we? | Their terms (last updated 2026-08-25, 1.8) name "Integrations" that embed Tailscale's functions "via an API or SDK": what `tsnet` is for. A client written by us, for the X51v, they don't mention | read in full text; not legal advice |

### 1. The PC

| | The switch covers | Tailscale app | Cost |
|---|---|---|---|
| **P1. LegacySync has its own node (Claude's pick)** | LegacySync and the X51v | not needed | a second small program beside LegacySync, in Go; its size isn't measured. Built with the Go tools |
| P2. LegacySync switches the app | the whole PC | needed | least work |
| P3. LegacySync's own node for the whole PC | the whole PC | not needed | a network driver and administrator rights; most to go wrong on a PC the user works on |

P2 can be added to P1: where the app is installed, a second switch for it.
The PC must be on and awake for any of them.

### 2. The X51v

| | How | For | Against |
|---|---|---|---|
| **X1. Everything through LegacySync (Claude's pick, first)** | All the X51v's connections go inside our one sealed link, and LegacySync makes them from the PC. In the dock its internet already works this way (the relay dials for it) | One switch for everything; the same in the dock, at home and away; no VPN client in ROM; the PC does the heavy work | The X51v isn't a device in Tailscale's own list. Away, it comes in by a Funnel address, which is public and has a speed limit Tailscale doesn't name |
| X2. The X51v is a tailnet device | Our own client on it, going out at LegacySync's node | The real thing: listed, ruled and removable in Tailscale's page; reaches every tailnet machine; nothing public | The most work (way C below); 45 to 80 KB of ROM and 40 to 80 KB of RAM while on (estimates); a client of ours may need Tailscale's word |

**X1 first, X2 after** loses nothing: the switch, the one link and the PC's
half are the same, and X2 only changes how the X51v reaches the PC.

What X1 still needs, so it isn't undersold:

- **Many connections in one.** Today the link carries LegacySync's own things.
  It would carry any app's connections, with a credit each way: the same
  mechanism the film channel needs, built once.
- **A second TLS session.** The X51v has one. Away, the link itself uses it,
  so a secure radio station inside the tunnel needs another: 44,624 B of heap
  and 15,688 B of stack more, by today's measurements.
- **Its own name lookups** go through the PC too, or they would show where
  the user is.
- **What isn't a TCP connection** has to be listed app by app.

### 3. If the tunnel drops

| | |
|---|---|
| **D1. Everything stops and says so (Claude's pick)** | Nothing leaves unprotected without the user knowing. One tap turns the tunnel off to go on without it |
| D2. It goes on without the tunnel | Never cut off, but then "on" can't be trusted |

### 4. When it is on

| | |
|---|---|
| **W1. Until the user turns it off (Claude's pick)** | What a switch means |
| W2. On by itself away from home, off at home | Less to think about; needs to know home from away |

Speed and battery through the tunnel are not measured for any of these: R1165
measures the link, and is wanted before the user relies on it.

The on and off screens, on the PC and on the X51v, are drawn for the user to
pick from once 1 and 2 are answered: they decide what a switch can say.

## The two ways, in detail

- **Way A:** the PC runs Tailscale's own program, and its Funnel gives
  LegacySync's one port an internet address. The X51v needs only TLS.
- **Way C:** the X51v is a device on the tailnet itself. The pick; the
  design is below, and nothing is built before the user has seen it.

## Way A

| Part | State |
|---|---|
| TLS 1.3 and 1.2 on the X51v | built; used by secure radio stations. One connection on the X51v: 874 ms to prove the server's name, 44,624 B of heap, 15,688 B of stack (card log) |
| LegacySync answers a sealed connection that comes through Tailscale | built 2026-12-16, host-tested |
| The X51v's half: our own sealed link inside the TLS | built 2026-12-25 (`rp_player::near::Inside`), host-tested against LegacySync's own server |
| Strangers on the internet can't fill LegacySync's places | built 2026-12-25: 10 s in all to show the key, the home network's places counted apart |
| The address set, and switched off again | built 2026-12-25: `legacysync away <address>` and `off` |
| On the X51v, over a real Funnel | **not run** (R1164) |

**Two layers, two jobs.** TLS proves the address's name. The seal inside it
(ChaCha20-Poly1305 under the key the dock handed over) proves the X51v and
the PC to each other. Tailscale's program on the PC ends the TLS, so without
the seal it would see the key and every word; now it sees neither.

**A radio or web page never comes here:** only LegacySync's own address, with
its key, goes this way. At home the X51v still finds the PC directly and
Tailscale isn't used.

### What Funnel does and doesn't give

From Tailscale's page (last validated by them 2026-01-20), read 2026-12-25:

- It is a beta feature, on every plan, free included.
- It listens on 443, 8443 or 10000 only.
- **Its speed is limited, and Tailscale doesn't say to what.** Music at 96 to
  160 kbit/s is a small load. Whether a film (0.8 to 1.5 Mbit/s, an estimate)
  fits is unknown until measured. Nothing about films away should be promised
  before that.

### The steps, with the Tailscale app

This is way A by hand. With P1 above, LegacySync does it itself and only step 4's web page is left to the user.
Claude takes none of these: they change the Tailscale account, and put one port of the PC on the internet. They
wait until LegacySync and the X51v both have this build.

1. Tailscale's program is running on the PC and signed in.
2. See whether port 443 is already in use. "No serve config" is the answer
   wanted; if something is listed, stop and tell Claude.

   ```powershell
   tailscale funnel status
   ```

3. Know this first: turning it on gets the PC a certificate, and
   certificates are listed publicly for good. The PC's Tailscale name will
   be readable by anyone. To use another name, rename the PC in Tailscale's
   admin page before step 4.
4. Turn it on. The first time, Tailscale opens a web page asking to allow
   Funnel (and HTTPS and MagicDNS if they are off): that page is the to
   approve.

   ```powershell
   tailscale funnel --bg --tls-terminated-tcp=443 tcp://127.0.0.1:8443
   ```

5. Read the PC's address, `https://<pc>.<tailnet>.ts.net`:

   ```powershell
   tailscale funnel status
   ```

6. Give it to LegacySync, with that address in place of the example:

   ```powershell
   & "$env:LOCALAPPDATA\Programs\RetroPane LegacySync\legacysync.exe" away https://my-pc.my-tailnet.ts.net
   ```

7. Put the X51v in the dock once with Music open, so it learns the address.
8. Try it away from home, or on a phone's hotspot: Wi-Fi on, out of the dock,
   Music, Spotify.

To switch it all off again:

```powershell
tailscale funnel --tls-terminated-tcp=443 off
```

```powershell
& "$env:LOCALAPPDATA\Programs\RetroPane LegacySync\legacysync.exe" away off
```

It must be `--tls-terminated-tcp`, not the plain `tailscale funnel 8443` of
Tailscale's examples: that one speaks web pages, and would break the link.

## Way C (X2, the pick): the X51v on the tailnet itself

### What it would give over way A

- No port of the PC on the internet.
- Every computer on the tailnet, not only LegacySync: a media server, a NAS,
  a calendar, Remote Desktop.
- The X51v listed in Tailscale's own page, with its rules, and removable
  there if it is lost.
- No use of Funnel, so not its unnamed speed limit. Tailscale's relays have
  limits of their own; a direct path has none.

### Whether we may

Not settled, and not legal advice.

- **Against:** Tailscale's terms (2.3) bar copying or making
  "derivative works from" the Services, and developing anything that could
  "compete with the Services". They don't mention clients written by others.
- **For:** since our check of 2026-10-17 Tailscale has published a client
  library of its own in Rust (`tailscale-rs`, BSD-3-Clause, marked work in
  progress), and its page encourages people to "build things with it".
- A stranger's client for the ESP32 (MicroLink, MIT) reports working with
  Tailscale's own servers in November 2026.
- Headscale, an open stand-in for Tailscale's servers, needs no permission.

**So** (2026-12-25): Tailscale is not asked (the words above), and way C
stands. What their terms leave open stays open, and is handled in two ways:

- Our client is built and tested against Headscale. It speaks to Tailscale's
  own servers only once the user signs in with it themselves.
- **It never depends on them saying yes.** If their servers refuse our client,
  the X51v goes through LegacySync's node on the PC instead (X1), which is
  Tailscale's own library. The switch works either way, and the page says
  which way is in use ("Internet goes through your PC"). A refusal is not a
  dropped tunnel, but nothing leaves outside while it changes over (D1).

So both ways share the switch, the "everything through it" part and the drop's
rules, and only what is underneath differs.

### What it is made of

Tailscale's Rust library can't run here as it is: it needs an operating
system with threads and a standard library, and lists Linux, macOS and
Windows only. It is the reference to read, with its notice kept wherever code
is used.

| Part | Have | New |
|---|---|---|
| Signing in to the tailnet (Noise, then HTTP/2 and JSON) | Noise and its ciphers (`rp-devlink`, `rp-crypto`) | the handshake's third pattern, BLAKE2s, a small HTTP/2, a JSON reader that never holds the whole list |
| WireGuard, the sealed packets | X25519, ChaCha20-Poly1305 | BLAKE2s, its handshake, timers, counters |
| The relay (works from any Wi-Fi) | TLS, already on the X51v | its framing, one more cipher (XSalsa20) |
| A direct path, PC to X51v | UDP (`rp-net`) | finding each other through two routers; later, only if the relay is too slow |
| TCP inside the tunnel | `rp-net` | a second address on it |

Iterate: Tailscale's client keeps the whole tailnet, a stream open to its
servers and a relay connection up at all times. Ours keeps only the machines
the pick was, connects when something asks for one and lets go after,
because the X51v only ever calls out. That is where the memory and the
battery are saved.

Checked in Tailscale's own code, 2026-12-25: the sign-in is Noise `IK` with
BLAKE2s, then HTTP/2; the list of machines comes compressed only if asked; a
machine offering itself as an exit also answers name lookups.

### How ours works (the picks P1 and X2)

| | Tailscale's client | Ours, and why |
|---|---|---|
| The list of machines | Kept whole, in Go's memory | Read as it comes; only the machines that offer an exit are kept, 142 B each. A tailnet of 5 or 500 costs the same RAM |
| HTTP/2 | Go's whole library | One question at a time, with the header table turned off by the standard's own setting, so nothing has to be unpacked |
| Compression | zstd asked for | Not asked for: no unpacker |
| Staying connected | A stream and a relay connection always open | Switched on, it costs nothing until something wants the internet; it lets go when nothing does |
| The path | Direct where it can, else the relay | The same, **direct from the first version**: all of the X51v's traffic goes this way, and through the relay every byte is sealed twice |
| Names | A resolver on the machine | Asked through the exit, never of the Wi-Fi's own server, which would see every name |
| Its keys | A file | Sealed to this X51v with the key the list of allowed PCs has (ADR-0029); a card in another machine is no use |

- **Signing in:** the X51v asks Tailscale for a sign-in address and gives it
  to LegacySync, which opens it in the PC's browser. He approves there, as
  for any new device: no key to copy, no password typed on the X51v. Away
  from the PC, the address is shown to type into a phone.
- **Which exit:** LegacySync's node first. The page lists every machine that
  offers itself, by name, lit if it is there; one tap changes it. A PC with
  Tailscale's own app is one of them once "Run as exit node" is on there.
- **The user approves each exit once** in Tailscale's admin page,
  LegacySync's too. That is Tailscale's rule; we can only open the page
  for the user.
- **In the dock** the tunnel runs over the cable the same way.
- **Outside the tunnel,** by need: joining the Wi-Fi, finding Tailscale's
  servers, the tunnel's own packets, and the dock and LegacySync at home
  (sealed already). Everything else goes in or doesn't go.
- **IPv6** isn't sent at all while the tunnel is on, so nothing slips past.
- **Funnel is then not needed.** The X51v reaches LegacySync's node inside
  the tailnet, with our seal inside. Way A stays only until this works.
- **Hostile input:** everything from the relay, the control server and the
  exit is parsed with fixed room and fuzzed (docs/security.md).

### What it costs

The new parts were written small, as a trial outside the OS, and built for
the X51v's processor on 2026-12-25. Its BLAKE2s and its relay cipher give
published answers; it has never spoken to a server.

| | Figure | Kind |
|---|---|---|
| ROM, the protocols: sign-in, HTTP/2, the list, WireGuard, the relay, finding a direct path | **10.7 KB** (Thumb) or 14.9 KB (ARM) | **measured**, the trial |
| ROM, what joins them: the states, retries, sign-in, the second address, the keys kept, the log | 15 to 25 KB | estimate |
| ROM, the page and its switch | part of LegacySync's app | not measured |
| ROM, reused | TLS, X25519, ChaCha20-Poly1305: in the OS already | measured |
| RAM, off | none: not loaded | design |
| RAM, the states: 16 exits 2.4 KB, two sets of keys 0.5 KB, readers 0.5 KB, one packet 1.6 KB | **5 KB** | **measured**, the trial |
| RAM, packets waiting each way | 16 to 32 KB | estimate; set by R1165's speeds |
| RAM, through the relay | 44,624 B of heap and 15,688 B of stack more, for TLS | measured on the X51v; not used on a direct path |
| Starting | five curve operations for each handshake | not timed on the X51v |
| Speed and battery | | **not measured**: R1165 first |

The earlier estimate here (45 to 80 KB of ROM, 40 to 80 KB of RAM) was too
high for ROM.

**A second TLS session.** Through the relay the tunnel holds one, and a
secure radio station inside it needs its own. The X51v has room for one
today: 60 KB of RAM more, only while both are in use.

### The order of work

1. The one place all the X51v's connections go through, with either way under
   it: the X51v's own client, or LegacySync's node when that is refused.
2. The tunnel's own crate, host-tested against `tsnet`'s side with Headscale
   on the PC (the Go tools are there), a refused sign-in among the tests.
3. LegacySync's node, its switch, and the exit.
4. The X51v: the switch, the exits, everything through it, the drop.
5. On the X51v, with the user's "ready": speed, battery, and pulling
   the Wi-Fi mid-song to see that nothing leaves outside.
