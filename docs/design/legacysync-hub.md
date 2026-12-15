# LegacySync as the home hub: Spotify, the browser's helper, and Tailscale (R789)

The owner, 2026-12-14: "look into our browser plans too about offloading
the too intensive work to our PC, could we put spotify funtionality,
browser funtionality, and Tailscale tunnel funtionality, so you can remote
in from anywhere with wifi, all into our legacysync windows app?!"

Yes. LegacySync (ADR-0028, the Windows companion) was already planned as
the "Bridge host" (DESIGN.md §10b's companion line, §10.1's tiers 2 and
3), and Tailscale's decided first stage is a home machine as the gateway
(apps-and-packs.md §7c: "A until C exists"). This page puts the three in
one program with one secure link to the X51v. A plan; nothing built yet.

## What the plans already say (findings)

- **Browser (DESIGN.md §10.1, decided 2026-10-10):** on-device first.
  Tier 1, Native, does everything on the X51v. Tier 2, Assist: only the
  JavaScript runs on a helper, which sends back the page structure. Tier
  3, Bridge: the helper renders the page and the X51v shows it and sends
  input, the last resort for heavy web apps. The browser remembers each
  site's tier and retries Tier 1 after updates.
- **Tailscale (apps-and-packs.md §7c, decided 2026-10-17):** way A first,
  a home machine on the tailnet makes the home services reachable; way C,
  RetroPane's own tailnet client, later as an OS service and pack. Way B
  (plain WireGuard to a gateway) not planned. The official client runs on
  the home machine, so way A raises no terms question.
- **LegacySync today:** `cargo xtask net` (`pc/legacysync`) answers the
  X51v's `RPNET` lines over the cradle's USB serial: weather, radar,
  address look-ups, photos, files, a keep-alive. ADR-0028 L5 plans a
  partnership: the device's yes once, a key kept, every later link checked
  with it.
- **Spotify (docs/design/spotify.md):** Soloist on the PC, its local
  WebSocket bridged by LegacySync, browsing through the owner's personal
  Web API app, the sound to the X51v over Bluetooth.

## Ours (rule 0)

What others do: one companion program per job (ActiveSync for sync,
Browservice or WRP for a rendering proxy, Tailscale's own app for the
tunnel, a Raspberry Pi for a Spotify speaker), each with its own port,
its own pairing and its own security. Ours: **one hub, one link**.

- **One link, every job on it:** the X51v and LegacySync keep one
  authenticated, encrypted session: the device link already designed and
  accepted (docs/legacysync/device-link.md: Noise XX pairing with a
  6-digit code on the X51v's screen, then Noise KK each time; `rp-crypto`'s
  X25519 and ChaCha20-Poly1305, tested against OpenSSL), not a second
  security scheme. Weather, files, Spotify, the browser's helper and the
  rest are channels inside it, each with its own priority (a key press
  before a page tile, sound control before a download). The same session
  runs over whatever carries it: **USB** in the dock, **Wi-Fi** at home,
  **Tailscale** away (below). The X51v never needs to know which.
- **Away from home through Tailscale, way A, without a public port:**
  LegacySync's PC is on the owner's tailnet with Tailscale's official
  client. For the X51v to reach it from any Wi-Fi before RetroPane has its
  own tailnet client (way C), Tailscale Funnel exposes **only LegacySync's
  link port** with a real certificate; the X51v connects over TLS (R642,
  the owner's yes given) and then the partnership's own encryption inside
  it, so a stranger reaching the port gets nothing without the X51v's key
  (and repeated failures close it). Later, way C makes the X51v a real
  tailnet node and the Funnel goes away.
- **The browser's helper:** LegacySync hosts tiers 2 and 3 with the PC's
  own engine (WebView2, the Edge engine every Windows 11 PC has, so
  nothing extra is shipped): Assist runs the page's scripts and sends the
  finished page structure, compressed; Bridge renders and sends only the
  changed tiles at the X51v's 480 x 640, as 16-bit or palette pictures
  compressed with our LZ4 (the X51v's decompressor is already in the
  image), with scrolls sent as moves, not new pictures. The X51v's 802.11b
  carries 4 to 5 Mbit/s, so the helper sends what changed, never a video
  of the screen. On-device first still holds: the helper is used per site,
  only where Tier 1 can't cope.
- **Spotify:** Soloist on the same PC (Spotify's official build for x86_64
  Windows), started and watched by LegacySync, its WebSocket kept on
  127.0.0.1 and reached only through the hub's link; browsing through the
  Web API app with its token kept on the PC. **The sound, the owner's
  decision (2026-12-14):** LegacySync takes Soloist's sound on the PC
  (Windows' per-process loopback capture of Soloist alone, never the
  PC's other sound) and streams it over the hub's encrypted session to
  the X51v's Spotify app, at home over Wi-Fi or the dock and away through
  Tailscale. Nothing is saved anywhere: the stream is played and gone.
  The owner was told first, plainly, that Spotify's developer terms name
  "capture" of the stream and that the worst case is Spotify switching off
  the Web API app or acting on the account; his words: "this wouldnt be
  anyting other then projecting a paid service onto another device". At
  home the X51v can still be the PC's Bluetooth speaker (spotify.md route
  B), and the phone's route A stays for when no PC is up.
- **The stream's codec (Claude's call, the owner's delegation
  2026-11-30):** what Remote Desktop and most casting do is send
  uncompressed or fixed-rate audio. Ours: AAC-LC at 256 kbit/s on a
  home link and HE-AAC at 64 to 96 kbit/s away, chosen from the link's
  measured rate and changed on the fly, encoded on the PC by Windows'
  own Media Foundation AAC encoder (nothing to download) and decoded on
  the X51v by `lib/aac` (HE-AAC whole via SBR, C120), SBC as the fallback
  (the decoder of R786 step 1). Every packet carries a sequence number and
  its first sample's time, so the X51v's receive path (`rp-bt`'s
  `sink::Receiver`: the jitter buffer that grows and shrinks with the
  link, the clock matching) plays the PC's stream exactly as it plays a
  phone's. Why it wins: a quarter of SBC's bits for better sound, so a
  café's Wi-Fi carries it, and one receive path for both sources.

Why ours wins: one program to install, one pairing, one encrypted link
that works docked, at home and anywhere with Wi-Fi; each heavy job runs
where it is cheap (the PC) and the X51v gets only small, compressed
results; nothing listens on the internet except one port that is useless
without the X51v's key.

## Security (docs/security.md)

- LegacySync's link refuses every connection that doesn't prove the
  partnership key; the Soloist WebSocket and the browser engine never
  listen beyond 127.0.0.1.
- The Funnel exposes one port, LegacySync's, never the PC's other
  services; the owner can switch it off in LegacySync (off by default).
- The browser's helper runs WebView2 in its own profile, no saved
  passwords, cleared on a switch; pages it renders are the user's own
  browsing, sent only to the paired X51v.
- Tokens (Spotify's, Tailscale's) stay on the PC in Windows' credential
  store, never on the X51v or in the repo.

## Steps

| Step | What | Waits on |
|---|---|---|
| H1 | The hub's link as one session with channels (today's `RPNET` lines become one channel of it), over USB first | ADR-0028 L5's partnership (the device's random number source, its line in ADR-0028) |
| H2 | The same session over Wi-Fi at home (LegacySync found on the LAN by name, the X51v's yes once) | H1 |
| H3 | Spotify through the hub: Soloist started by LegacySync, its sound captured per process and streamed (AAC, SBC fallback) on a channel of the session to the X51v's receive path, browsing through the Web API | H1, R786 step 3 (the receive path) |
| H4 | Away from home: Tailscale Funnel to LegacySync's port, TLS on the X51v | R642 (TLS), H2 |
| H5 | The browser's helper, Assist then Bridge | the browser's Tier 1 (Phase 8's NetSurf port) |

LegacySync's own window (the hub's switches, the partnership, the logs)
is a look: mock-ups for the owner (rule 5) before it is built.
