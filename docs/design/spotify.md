# Spotify on RetroPane (R786)

The owner, 2026-12-14: Spotify on the X51v from his Premium account.
What is built: Spotify's official Soloist player runs on his PC, started
and managed by LegacySync; LegacySync streams Soloist's sound to the X51v,
straight over the home network when both are on it and through Tailscale
away (the owner, 2026-12-16), where it plays in the core
Music app with Spotify's library (playlists, albums, liked songs, search)
in Music's pages through the Web API (the hub's step H3 in
[legacysync-hub.md](legacysync-hub.md)). Out of scope by the owner's
rule: librespot, reverse-engineered protocols, credential extraction,
redistributing Spotify's binaries. Researched 2026-12-14; sources at the
end.

## Findings

- **Spotify Soloist** (launched 2026-08-13) is Spotify's own headless
  Spotify Connect receiver, "built on the same playback engine as the
  other Spotify apps". It runs on Linux (ARMv7, AArch64, x86_64, sound
  through PipeWire or PulseAudio), Apple Silicon macOS 13+, and **x86_64
  Windows** (WASAPI). So the owner's own PC is a companion, not only a Pi.
  A Premium account sets it up (its API key); then Free and Premium users
  can pick it in their Spotify app. Premium adds lossless (24-bit/44.1
  kHz) and crossfade.
- **Its WebSocket API** (opt-in, `--ws ADDR:PORT`): JSON text frames.
  Events: `auth_state`, `playback_state` (status, item, context, position
  with its timestamp and speed, volume, options, `available_actions`),
  `track_changed`, `playback_changed`, `volume_changed`, `device_changed`,
  `context_changed`, `options_changed`, `position_sync`, `queue_changed`
  (up to 80 upcoming with full metadata). Commands: `get_state`,
  `get_queue`, `play` (optionally a URI), `pause`, `skip_next`,
  `skip_prev`, `seek`, `set_volume`, `set_shuffle`, the two repeat
  commands, `add_to_queue`, `activate`, `deactivate`. Covers come as
  `https://i.scdn.co/...` URLs in four sizes. **It has no
  authentication, authorization, TLS or Origin checks**, and Spotify says
  to keep it on 127.0.0.1.
- **Spotify's Web API** gives the library and search that Soloist's
  WebSocket lacks: the owner's Premium allows a personal Web API app
  (Development Mode since 2026-02-11: the Premium owner, up to 5 users, a
  smaller set of endpoints).

- **What the Web API gives a personal app now** (Spotify's February 2026
  changelog, read 2026-12-15): `GET /me/playlists`, `/me/tracks`,
  `/me/albums`, `/me/player/recently-played`, `/albums/{id}/tracks`,
  `/playlists/{id}/items` (renamed from `tracks`, its entries' `track`
  now `item`) and `/search` (10 results a page at most, 5 by default).
  **A playlist's songs come only for the owner's own playlists**; one made
  by someone else or by Spotify gives its name and cover alone, so Music
  shows it as one row that plays whole (Soloist's `play` takes its URI).
  No several-at-once endpoints: an album's songs are asked when it is
  opened, not ahead for all.
- **Signing in lasts six months** (Spotify, 2026-06-18): the refresh token
  ends six months after the sign-in whatever is refreshed since, answered
  `400 invalid_grant`. The PC keeps the sign-in's date, says so a week
  ahead, and at the end asks for one new sign-in in its browser. The
  redirect is `http://127.0.0.1:<port>`, never `localhost`.

## How it works

- **On the PC (LegacySync):** LegacySync starts Soloist with `--ws
  127.0.0.1:0`, reads `ws.addr` and `ws.port`, and keeps one WebSocket to
  it, never opened to the network. It takes Soloist's sound alone
  (Windows' per-process loopback capture, never the PC's other sound),
  encodes it as AAC-LC with Windows' own encoder (`stream::aac`, built:
  96 to 192 kbit/s, chosen from the link's measured rate and changed on
  the fly), and sends each frame with a sequence number and its first
  sample's time. Soloist's events become small binary messages (strings cut
  to what the screens show, the queue's first 20, covers fetched once per
  album at 200 px and sent as small JPEGs); the X51v's commands go back,
  checked against Soloist's last `available_actions`. Browsing and search
  go through the Web API app, its OAuth token kept on the PC (signed in
  once in the PC's browser; never on the X51v, never in the repo): the
  library's playlists, albums, liked songs, recently played and search,
  each item with its URI for Soloist to play.
- **At home, no tunnel** (the owner, 2026-12-16: "have local play, not
  needing the tailscale, if your computer and the pda are on the same local
  network"; "The home network" below).
- **Away, the tunnel:** the stream and the control go through Tailscale
  (2026-12-14, then for home too: "Its only going to steam though a
  tailscale tunnel, not through bt"): Tailscale's Funnel to LegacySync's one port
  (legacysync-hub.md's way A), TLS on the X51v (R642), LegacySync's own
  partnership-keyed session inside it.
- **On the X51v:** Spotify is a source in the core Music app (the owner,
  2026-12-14), not an app of its own: Music's library pages list Spotify's
  playlists, albums, liked songs and search beside the card's music, and
  its Now page plays either: cover, title, artist, album, position
  interpolated from `position_sync`, the queue, shuffle and repeat,
  volume. The sound: the stream's frames into `rp-bt`'s `sink::Receiver`
  (built: the jitter buffer that grows at an underrun and shrinks after a
  clean minute, lost packets as silence of their length, the PC's and the
  X51v's clocks matched by a resampler under a PI loop), decoded by
  `lib/aac`. When Soloist is logged out, Now says to sign it in on the PC
  once.

## Rule 0

| | What others do | Ours | Why ours wins |
|---|---|---|---|
| The sound | Remote Desktop and casting send PCM (1.4 Mbit/s) or a fixed rate | AAC-LC from Windows' own encoder, 96 to 192 kbit/s from the measured link | A hotspot carries it; nothing installed on the PC |
| The buffer | A fixed 200-500 ms, PCM | Compressed frames, the depth the link needs (60-500 ms), the clocks matched continuously | Less delay on a good link, no dropouts on a bad one, a quarter of the memory |
| Control | A remote app beside the player | Spotify inside Music, the card's music and Spotify's in one library | One place for all the owner's music |

## Costs

| | |
|---|---|
| Network | 96 to 192 kbit/s of sound plus small control messages |
| CPU | AAC-LC decode on the PXA270 (to measure on the device) and the resampler's few multiplies a sample |
| RAM | the receive path's 24 KB ring and the AAC decoder's arena; covers in picture slots |
| Latency | the jitter depth (60-500 ms) plus the link's; commands in a round trip |
| Battery | Wi-Fi on while streaming: the ACX100's cost, measured against local playback |

## Where it lives

- **The shell (resident):** the receive path and the AAC decode, so the
  sound keeps playing in any program, as the radio does.
- **The Music program (its own slot):** the screens and the client of
  LegacySync's Spotify channel.
- **LegacySync on the PC:** Soloist, the capture, the encoder, the Web API.

## Failure modes and reconnects

- The hotspot drops: the buffer plays out, then Now says "Reconnecting";
  the session comes back on its own and the stream resumes, the buffer a
  step deeper.
- The link slows: LegacySync steps the bit rate down (192, 160, 128, 96)
  before the buffer runs dry, and back up after.
- The PC sleeps or LegacySync stops: Now says so; nothing on the X51v waits
  forever.
- Soloist restarts (a new port) or logs out: LegacySync rereads the port
  files; Now shows the state; commands wait for `auth_state` logged in.

## Device tests (each with its measurement)

1. Ten minutes on the owner's home Wi-Fi, straight to the PC, at 5% volume:
   underruns, lost packets, the depth's range, the clocks' drift in ppm,
   AAC decode CPU %.
2. The same on a phone hotspot: the bit rates chosen, underruns.
3. The hotspot switched off and on: time to "Reconnecting", time to sound.
4. Commands' round trips; Now correct after a reconnect; cover time.
5. Battery: mA over 30 minutes against the same song from the card.

## The first slice

The hub's step H3 ([legacysync-hub.md](legacysync-hub.md)): the PC's AAC
stream encoder (built: LegacySync's `stream::aac`), Soloist's sound
captured per process, the stream through the Tailscale tunnel, the X51v's
receive path (built) playing it in Music, Spotify's library in Music's
pages through the Web API.

Where it stands (2026-12-14 night, K12 in the roadmap):

- **K12a, built (host-tested):** the capture (`stream::loopback`, Soloist's
  process alone), the encoder, and the server (`stream::serve`): one
  listener's plain HTTP stream of ADTS frames, keyed with a 128-bit key
  the PC made. `legacysync spotify` runs it and prints the address. On
  the X51v, Music's Open URL plays it as a station, the address kept in
  its history, so it is typed once. Since 2026-12-16 it answers requests in
  the clear from the PC itself only; the X51v comes by the home network's
  sealed link or Tailscale's (below).
- **K12b, next:** TLS in the station path (rustls, R642's yes), so the
  Tailscale Funnel address (HTTPS) plays away from home.
- **K12c, the PC's half built (host-tested against stand-ins, not yet
  against Spotify: it needs Soloist on the PC, and the owner's own app and
  sign-in):** `legacysync spotify-login <client id>` signs in once in the
  PC's browser (PKCE, the token sealed to the Windows account), and
  `legacysync spotify` serves the one connection below. **Next:** the
  X51v's end of it, and Music's pages on it (they follow the owner's pick
  of Music's new look, R813).

## One connection

A streaming app opens a connection for each job: sound, library, remote
control, covers. On the X51v each secure one costs a handshake's curve
sums and a session's RAM, so ours is one (`lib/hublink`, the same code at
both ends; the PC's end `stream::link`, `GET /link?k=<key>`):

- **Down:** pieces of at most 1 KB, each with 5 bytes before it (kind, the
  ask it answers, whether it is the last, length): `A` sound (ADTS
  frames), `L` a library page, `S` what plays, `C` a cover, `E` why not.
  The sound goes first; at most two other pieces between two reads of it,
  so a page or a cover never holds it back.
- **Up:** a line an ask: `<n> sound 1`, `page l=songs&from=50`, `cover
  <address>`, `play <uri> <album or playlist>`, `pause`, `resume`,
  `next`, `prev`, `seek <ms>`, `shuffle 1`, `repeat 0|1|2`, `queue <uri>`,
  `add <uri> <playlist>|liked` (answered with that list's page it is on).
- **A page's lines:** `T`, the list's count, the first row; then by tabs:
  kind (`S` song, `A` album, `P` a playlist that opens, `p` one that plays
  whole), URI, name, artists or owner, album, ms or songs, cover.
- **A song inside a list:** Soloist's `play` takes a URI and starts a list
  at its first song only, so a song in its place goes through the Web
  API's play on Soloist's device (named `LegacySync`); a liked song plays
  on through the page it was tapped on.
- **The newest connection has the sound,** so an X51v back from a lost
  network never waits behind its own dead connection.
- **Security:** the key before anything; covers fetched from Spotify's
  picture hosts alone; a URI is letters, digits and colons or it is
  refused; Soloist's WebSocket, which has no sign-in, is spoken to on
  127.0.0.1 by LegacySync only.
- **The tunnel:** Tailscale's Funnel must forward it as raw TCP
  (`--tls-terminated-tcp`): an HTTP proxy would hold back the asks, which
  come up after the request.

## The home network

`lib/hublink/src/near.rs`, the same code at both ends (2026-12-16;
host-tested, not yet run on the X51v).

1. **Found.** The X51v calls out to the network (a 48-byte UDP broadcast to
   port 8443, three times in half a second) with a fresh number. LegacySync
   answers with its port and an HMAC of both under the key the dock handed
   over. No address is kept, so the router may give the PC another any day.
   A cast app finds its receiver by multicast DNS, which tells everyone on
   the network what it is; ours is silent to anyone else.
2. **Proven and sealed.** The X51v connects and says a fresh number, the PC
   says its own, and both work out a key for each direction from the dock's
   key and the two (HMAC-SHA256). Every frame after is ChaCha20-Poly1305.
   TLS's curve sums take the X51v about a second; this is four HMACs. The
   dock's key never crosses the network, a recorded connection played again
   opens nothing, and a machine passing the bytes along reads nothing.
3. **Away.** No answer in half a second, or one that breaks off as it opens,
   and the X51v goes by the address it has: Tailscale's, over TLS. It looks
   at home first each time it connects, and again when Wi-Fi joins another
   network.

With no Tailscale at all, `legacysync spotify` alone is enough: the dock
hands over `http://legacysync/link?k=<key>`, a name never looked up, for the
home network only. An address with a key is never asked for in the clear,
and LegacySync refuses a request in the clear that didn't come from the PC
itself (Tailscale's end of its tunnel). Windows Firewall asks once whether
LegacySync may be reached on private networks. A network that keeps its
machines apart (a guest network) has no home way; Tailscale's still works.

On the X51v (2026-12-15 night; host-tested, not yet run on it):

- `rp_player::hub::Source` is the one slot for what plays from the network:
  a station, or this connection. Music may open it to read the library in
  silence; playing asks for the sound over the same connection; it closes
  once neither wants it.
- Music asks with `CARDHUB`, its words as the body: `open <address>`,
  `shut`, `ask <words>`, `state`, `take`.
- `rp_app_music::pclib::Page` keeps a page's bytes as they came and reads
  each row where it lies (14 KB and 200 bytes, against fifty records of the
  longest names).
- **The address and key, at the dock (2026-12-15 night; host-tested):** a
  cast app finds its receiver by asking the whole network and pairs with a
  code; a radio's address is typed. Ours is given once to LegacySync
  (`legacysync spotify --address https://<this PC's Tailscale name>`; none
  for the home network alone),
  kept with its key in `x51v-link.txt`, and handed over the dock's own
  cable when Music asks the relay `HUB`. The relay hands over only an
  address of that one shape, and its log never says it. The key opens
  LegacySync's sound and library alone: Spotify's sign-in and Tailscale's
  keys stay on the PC.
- **Music's pages (2026-12-16; host-tested against a stand-in PC, not yet
  run on the X51v or against Spotify):** Lists shows Liked Songs, Albums,
  Playlists and Recently Played over the card's playlists once the dock has
  given the address; a search of the card offers the same words on Spotify.
  **Search Spotify** is Lists' first row (the owner, 2026-12-16: "search for
  play list and navigate spotify from the music app"): a field on the screen's
  keys and four kinds, Songs, Albums, Playlists and Artists. It asks by
  itself once the typing rests for 0.7 s (a phone asks at every letter, and
  each would be a round trip and a page here); a playlist search shows the
  owner's own first, matched on the PC, because Spotify's search leaves
  private ones out; an artist opens to their albums. Back goes through up to
  three lists, each where it was left.
- **Covers on the rows** (the same day): 44 px, from Spotify's 64 px picture
  (2 KB), for the rows on the screen alone, one at a time, after every list
  and key has had the connection, and dropped the moment one wants it. A
  streaming app asks for a whole list's at once. An album's songs show none:
  they all have its one cover.
  `apps/music/src/cloud.rs` asks (one page of fifty rows held, one question
  at a time, an answer looked for every 100 ms and given up after 30 s),
  `cloud_view.rs` draws, in the card's own rows. Until then no app's
  `CARDHUB` or `HUB` could be answered: neither was in the OS's list of
  questions (`wire.rs`).
- **One player:** the OS's player has Spotify's song as it has a station's,
  so next, back, seek, pause, shuffle and repeat from the deck, Today's card,
  the lock and a headset all reach Soloist (`Source::key`), and its song,
  place and cover stand on the deck as a card song's do. The place moves on
  between the PC's lines by the X51v's clock; it leads the sound by what the
  player and the link hold (a second or two, to be measured).
- **Nobody listening:** Stop, or a card song begun, tells the PC to pause
  before the connection closes; an X51v gone for a minute while it had the
  sound does the same at the PC's end; a connection with nothing asked of it
  for two minutes closes, so Wi-Fi isn't held up by an app left behind.
- **What plays next** (built 2026-12-16, host-tested, a real account and the
  X51v still to run): while Spotify plays, Now Playing's Up Next card shows
  the next two songs and its heading opens all Spotify gives (about 20,
  `GET /me/player/queue`), read once a song. A song held anywhere on
  Spotify's pages has its menu: play, add to the queue, to Liked Songs
  (`PUT /me/library`), to one of the owner's playlists
  (`POST /playlists/{id}/items`). The answer to the last two is the page the
  song now stands on, so it is seen there. The sign-in asks for these two
  rights beside the first ones.

## The owner's asks, 2026-12-17 (first run on the X51v, kit os-0041)

The first run worked end to end. Spotify's app picked LegacySync, Soloist
played on the PC, LegacySync streamed it over the home network, and the
X51v played it through the A50 with no break-ups. The owner then asked for
these, in his words. They are the Spotify line's work, in this order.

**1. Setup made simple** (R836; "this is a VERY convuluted way that we need
to set it up, can we simplify it at all?"). Setting it up took seven steps,
four of them in PowerShell or on Spotify's developer site. LegacySync's
Spotify page becomes one "Set up Spotify" flow:

| Step | Today | Built |
|---|---|---|
| Soloist itself | downloaded and unzipped by hand | fetched from Spotify's own download page into LegacySync's folder, on his yes in the window; never redistributed by us |
| Soloist's API key | `soloist setup-api-key` in PowerShell | pasted in the window, handed to `setup-api-key` on stdin; never written by us |
| Starting Soloist | by hand: `soloist -n LegacySync -w 127.0.0.1:0` (LegacySync's own start ran it bare and Soloist exited: "--device-name is required") | started and kept running by LegacySync with those options, at Windows sign-in too; no console window |
| The Client ID | a developer app made on Spotify's site | pasted in the window once; none at all once LegacySync carries its own (a registration on the owner's developer account; Spotify's development mode caps users and wider use needs its review: his call when it comes) |
| Soloist's sign-in | a Connect pick of "LegacySync" in Spotify's desktop app (the web player can't see an unsigned device; his phone didn't, on his network) | still one pick (only Spotify's own apps sign a Connect device in), walked through in the window and seen when done (Soloist's log, or the Web API's devices list); the X51v says "Sign in Soloist on the PC" until then, not silence |
| The address | the dock, once | unchanged (already automatic, once) |

After setup, daily use asks nothing.

**2. Now Playing complete for Spotify** (R838):

- The album cover (none showed: the hub's 200 px JPEG once per album
  never reached the deck).
- The song's length at the seek bar's right (missing).
- The route label: it said SPEAKER while the sound was on the A50.

**3. The sound's quality** (R838; "not sure that the quality is as high as
it should be"). Today the song is AAC at 96-192 kbit/s, the rate chosen
from the link's measured rate, then SBC to the A50: two lossy steps. Read
the chosen rate from this run's log and LegacySync's page first. Then:

- raise the floor where the link allows;
- send AAC on to a headset that takes AAC, without re-encoding, where the
  A50 does.

**4. Spotify easy to find** (R837; "list should be available in now
playing so its easy to find"). Lists is now Now Playing's sixth foot tab
(a402207d, on the next load). Other ways go to him as mock-ups:

- a Spotify key on the hero;
- Spotify's rows at the top of the flowing library.

**4b. The PC silent while the X51v plays** (the same run: "i dont think the
music is playing through the X51v ... i hear it through my headest because my
headset is also connected through my pc"). Soloist played aloud on the PC,
where the A50's base station is plugged in. Read this run's log first:
did the X51v receive and play Spotify's frames? Then Soloist plays into an
output nobody hears (`soloist -d`), and LegacySync captures only that.

**5. Music force-closed** during the run ("The music card keeps seeming to
crash ... its force closing"). He narrowed it: "the music card force closes when an album is playing" (Today's Music card, K1, with an album playing). Read os-0041's card log for the fault and
fix it before the rest.

## The owner's asks, 2026-12-18 (kits edd2b8e6 to 2e6aa28a)

His words, each with its row in [reminders.md](../reminders.md), where
its state is kept:

- **R861, where it plays is a switch:** "the spotify worked but
  unfortunatly is also sending me audio from the legacysync audio player on
  the PC, thay should be an option that can be turned on and off in case
  someone wants to stream spotify from legacysync and use it as a player on
  their pc". Measured the same day: the X51v's sound is Soloist's (the
  capture is right); muting Soloist in Windows' mixer silences the capture
  too; Soloist on an output nobody hears (`--audio-device`) keeps the
  capture whole (peak 550 against 583) and the PC quiet. That is 4b above,
  now a switch on LegacySync's Spotify page: **Plays on: X51v / This PC /
  Both**.
- **R862, search and playlists on the X51v:** "there is no way to search
  for spotify music or select music from the spotify play list". Built
  2026-12-16 (Lists, Search Spotify) and in his kit, but he didn't find
  it: too hidden, so it goes into the Music redesign (R864) where it can't
  be missed.
- **R870, LegacySync a player of its own, in step with the X51v:** "there
  should be a toggle on legacysync to play the music on the heaset or on
  pc, and there should also be a way to navigate spotify searches and
  featurs on legacysync so it can be used as a stand alone music app. this
  also needs to sync with the AXIM". The toggle is R861's. Search, the
  library and the queue on the PC's page use the hub's own calls, and what
  plays is Soloist's one state, so both screens show the same song, place
  and queue.

## Sources

- [Web API changes, February 2026](https://developer.spotify.com/documentation/web-api/tutorials/february-2026-migration-guide), [refresh tokens' six months](https://developer.spotify.com/blog/2026-06-18-refresh-token-expiration)
- [Spotify Soloist overview](https://developer.spotify.com/documentation/soloist), [its GitHub README](https://github.com/spotify/soloist), [the launch post](https://developer.spotify.com/blog/2026-08-13-introducing-spotify-soloist)
- [Soloist WebSocket API](https://developer.spotify.com/personal/documentation/soloist/reference/websocket-api), [Soloist command line](https://developer.spotify.com/personal/documentation/soloist/reference/command-line)
- Ours: `pc/legacysync/src/stream/aac.rs`, `services/bt/src/sink.rs`, `lib/aac`, legacysync-hub.md
