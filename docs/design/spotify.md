# Spotify on RetroPane, the legal routes (R786)

The owner, 2026-12-14: Spotify streaming without an unofficial client and
without breaking Spotify's terms. Two routes evaluated: (1) the X51v as a
Bluetooth A2DP sink and AVRCP remote for the official Spotify app on a
phone; (2) Spotify's official Soloist client on a companion (Raspberry Pi,
NAS or PC), controlled from the X51v over its local WebSocket API, the
sound to the X51v over Bluetooth. Out of scope by the owner's rule:
librespot, reverse-engineered protocols, DRM circumvention, credential
extraction, redistributing Spotify's binaries. Researched 2026-12-14;
sources at the end.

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
- **Spotify's developer terms** forbid "stream ripping" and anything that
  makes it easier "to capture or otherwise make permanent copies" of
  Spotify content. Sending a client's sound to a Bluetooth speaker is
  playback; capturing a client's output to send it on over the network is
  the line not to go near. So both routes carry the sound over Bluetooth
  A2DP, the ordinary speaker path, never a capture.
- **What Windows Mobile did:** Windows Mobile 5's Bluetooth on the X51v is
  a source only (stereo headphones); no Pocket PC was ever a sink. There
  is no vendor way to copy here.
- **Our Bluetooth stack today** (`services/bt`, `services/bt-x51v`,
  `services/sbc`):
  - Has: HCI over the BTUART (921,600 baud, HCILL sleep), L2CAP, SDP client
    and server (the allowed profiles' records only, ADR-0033 R11), legacy
    PIN pairing and bonds, Class of Device, AVDTP **as the source**
    (discover, agree SBC, open, start, a sink starting it), A2DP's media
    path **as the source** (RTP packing, BBR-style rate control from the
    radio's completed packets), AVRCP **as the target** (a headset's
    buttons) and as an absolute-volume controller, Wi-Fi coexistence
    (TI's Soft Gemini plus the Wi-Fi channel given to AFH), OBEX (Object
    Push and File Transfer servers), and an SBC **encoder** (6.2% of the
    CPU at 44.1 kHz, measured to the A50).
  - Missing for either route: AVDTP's sink side (a sink stream endpoint
    answering discover, capabilities and configuration, and taking the
    phone's start), the media path's receive side (RTP read, a jitter
    buffer, the two clocks' drift), an **SBC decoder**, the SDP records
    of an Audio Sink and an AVRCP controller, AVRCP **as the controller**
    (pass-through Play, Pause, Next, Previous sent; AVRCP 1.3's
    GetElementAttributes and RegisterNotification for the song, its
    status and its changes; AVRCP 1.6's cover art over BIP, an OBEX
    client), a discoverable "speaker" mode (Class of Device Audio,
    loudspeaker; inquiry scan on while pairing).
- **The BRF6150's limits:** Bluetooth 1.2, basic rate only (no EDR, no
  LE, no Secure Simple Pairing: a phone pairs with a PIN). Basic rate DH5
  carries 630-700 kbps on most hardware; the link to the owner's A50
  measured 198-231 kbps (that headset time-shares its radio with its base;
  docs/hw/bluetooth.md). A phone sending to a basic-rate sink uses SBC at
  about 229-328 kbps (Android caps a non-EDR sink at 229), which fits.
  The ACL buffers are 6 of 339 bytes. Wi-Fi shares 2.4 GHz: Soft Gemini
  plus the AFH host map already keep the hops off Wi-Fi's channel.

## The routes compared (rule 0)

| | What others do | Ours | Why ours wins |
|---|---|---|---|
| **A. Phone to X51v (A2DP sink + AVRCP controller)** | Car stereos and speakers: SBC only, a fixed 200-300 ms buffer, the song's title if the phone sends it, buttons pass-through | The sink in the OS loop's state machine (as our source is), a jitter buffer sized from the link's measured jitter, not a fixed 300 ms; the clocks' drift taken out by a sample added or dropped at the quietest point of a block (no resampler, ADR-0032's no rate conversion kept); SBC decoded in fixed point beside our encoder (the same tested filter, the subband synthesis instead of analysis); AVRCP 1.3's song and status, 1.6's cover through our OBEX; AAC offered too where the phone prefers it (iPhones do; our AAC decoder is already proven against FFmpeg) | Every service the phone has, official apps only, nothing to break when a service changes; better than a car stereo on the same 1.2 radio: less delay, the cover, AAC's quality from an iPhone |
| **B. Soloist on a companion, the X51v the remote, its sound over A2DP** | Soloist's own DIY examples: a Python script on the Pi beside it, the WebSocket on 127.0.0.1 | The PC side of our dock relay (`rp-legacysync`, already running on the owner's PC) connects to Soloist on 127.0.0.1 and carries its events and commands to the X51v over the relay's own session (USB when docked, Wi-Fi otherwise), never opening Soloist's port to the network; the relay fetches the covers (HTTPS on the PC) and sends them as small JPEGs, so the X51v needs no TLS for this; on a Pi, the same bridge as a small program of ours. The sound: Soloist plays to the system's output, set to the X51v as a Bluetooth speaker (the PC's Bluetooth or the Pi's own; PipeWire's `--pipewire-device` on Linux) | The full Spotify library, queue, shuffle and covers on the X51v with no phone; the unauthenticated port stays private; the same sink as A, so B costs only the bridge and the screens |
| C. Soloist's sound captured and sent over Wi-Fi | Network audio (RTP, AirPlay-like) | Not built | Capturing the client's output is the terms' "capture" line; and A2DP already carries it |
| D. Spotify Web API remote only | Remote-control apps | Not built first | The sound plays elsewhere, not on the X51v; B gives the same control with the sound here |

**The winner: A first, then B on top of it.** A is the sound path both
routes need (B's audio is A's sink), it works with any service on any
phone, and it is the most useful thing on its own. B adds the companion
control as a bridge and screens, with no new radio work.

## Route A, in full

- **A2DP sink:** a sink stream endpoint (SBC: 44.1 and 48 kHz, every
  channel mode, 16 blocks, 8 subbands, both allocations, bitpool 2-53;
  AAC as a second endpoint once measured). 48 kHz: played by the WM8750 at
  48 kHz if its clock tree allows (docs/hw/audio.md), else refused in the
  capabilities so the phone sends 44.1 (most phones default to 44.1).
- **The media path:** RTP read with its sequence numbers (a gap is counted
  and filled with silence, never stalls), frames into a ring of SBC frames
  (not PCM: 4 to 10 times smaller), decoded just ahead of the sound thread.
  The buffer's target depth starts at 120 ms and follows the measured
  arrival jitter (the 99th percentile over the last 10 s, plus a margin),
  between 60 and 300 ms.
- **The two clocks:** the phone's 44.1 kHz and the WM8750's drift tens of
  ppm apart (a few samples a second). The buffer's depth is the error; one
  sample is added or dropped per block at its quietest point while the
  depth is off target. Measured on the device (R-new below).
- **SBC decoder** (`services/sbc`): fixed point, the encoder's filter
  reused, bit-exact against FFmpeg's decoder on `tools/sbc`'s streams,
  then the synthesis in iWMMXt where it pays (R636's measurement shared).
  Decoding is lighter than encoding: under the encoder's 6.2%.
- **AVRCP controller:** pass-through Play, Pause, Next, Previous, sent from
  Music's keys, the hardware buttons and the volume sheet; absolute volume
  as the target (the phone's volume slider moves ours); AVRCP 1.3's title,
  artist, album, track number and length, play status and position, the
  changes by notification; AVRCP 1.6's cover through BIP's image thumbnail
  (200 x 200 JPEG, our JPEG decoder into a picture slot) where the phone
  offers it (Android does since version 10; iPhones send the song, and
  covers only on newer iOS: measured, not assumed).
- **Pairing:** Settings > Bluetooth > "Use as a speaker": discoverable for
  two minutes, Class of Device Audio/loudspeaker, PIN pairing (the phone
  asks for the PIN the X51v shows); the bond kept, the phone reconnecting
  on its own afterwards.

## Route B, in full

- **The bridge:** the relay on the PC (or our program on a Pi) starts
  Soloist with `--ws 127.0.0.1:0`, reads `ws.addr` and `ws.port`, keeps one
  WebSocket, and maps its events to small binary messages for the X51v
  (strings cut to what the screens show, the queue's first 20, covers
  fetched once per album at 200 px and cached). Commands go back the other
  way, checked against the last `available_actions`.
- **Browsing and search (Spotify's Web API):** Soloist's API plays a URI
  but has no library, search or playlists. The owner's Premium allows a
  personal Web API app (Development Mode since 2026-02-11: Premium owner,
  up to 5 users, a smaller set of endpoints); the bridge holds its OAuth
  token on the PC (signed in once in the PC's browser, never on the X51v,
  never stored in the repo) and answers the X51v's asks: the library's
  playlists, albums, liked songs, recently played, and search, each item
  with its URI, which Soloist then plays. The X51v sees only short lists
  and small covers.
- **On the X51v:** a Spotify app of our own (our screens, Spotify's
  official engine and API under it; named and branded as Spotify's design
  guidelines require for a third-party app), or Music's "Spotify" source: Now (cover, title, artist,
  album, position interpolated from `position_sync`), the queue, shuffle
  and repeat, volume, "Play on this Axim" (`activate`). When Soloist is
  logged out, Now says to pick the device in the Spotify app once.
- **The sound:** the companion's output set to the X51v (Route A's sink);
  docked, the control goes over USB and Wi-Fi can stay off.

## Costs

| | Route A | Route B (on top of A) |
|---|---|---|
| CPU | SBC decode under 6.2% (to measure); AAC more (to measure) | JSON is parsed on the PC; the X51v reads small binary messages: negligible |
| RAM | jitter ring of SBC frames: 300 ms at 328 kbps is 12 KB; decoder state about 1 KB; cover 200 x 200 in a picture slot (80 KB, the pool's) | queue and strings: 4 KB; covers in picture slots |
| Latency | 60-300 ms sound delay (the jitter target); AVRCP commands tens of ms | commands over the relay: tens of ms docked, more on Wi-Fi (measured) |
| Battery | Wi-Fi off: the radio receiving plus the speaker. Measured against local playback | Wi-Fi on for control unless docked: the ACX100's cost (measured) |
| rp-today size | sink, receive path and SBC decoder: about 10-16 KB of code, built for size. rp-today has about 6 KB left in its budget (2,279,524 of 2,285,568 B): the budget step goes with the measured size, recorded in the commit (the budget rule) | the client in the Music program (its own slot, not rp-today) |

## Where it lives

- **The shell (resident):** the sink session, the receive path, the SBC
  decoder and the AVRCP controller, beside the Bluetooth source already
  there. The sound must keep playing in any program, as the radio does.
- **The Music program (its own slot):** the screens (the phone's or
  Spotify's Now, the queue, the controls) and the bridge's client.
- **Settings:** "Use as a speaker" and the paired phones.
- **No pack.** The PC side is the relay's (`pc/legacysync`).

## Failure modes and reconnects

- The phone walks out of range: the buffer plays out, then Now says
  "Paused: the phone is out of range"; the X51v pages the bonded phone
  every 5 s for a minute, then every 30 s, with no user step.
- A call on the phone: the phone suspends the stream; Now says "Paused on
  the phone" and resumes when the phone starts it again.
- A gap in the packets: silence for the gap, counted in the log.
- The phone sends a setting the sink can't play: refused in the
  capabilities, never accepted and dropped.
- Soloist restarts (a new port) or logs out: the bridge rereads the port
  files; Now shows the state; commands wait for `auth_state` logged in.
- The relay or Wi-Fi drops: Now keeps the last state, greyed, and the
  sound (over Bluetooth) is not affected.

## Device tests (each with its measurement)

1. Pair the owner's phone, stream 10 minutes at 5% volume: underruns,
   packet gaps, the jitter target's range, decode CPU %, the clocks'
   drift in ppm.
2. The same with Wi-Fi on and busy (the weather fetching): underruns with
   coexistence on against off.
3. Walk away and back: time to pause, time to resume after return.
4. AVRCP: each command's round trip in ms; the song's details on screen
   within a second of a track change; cover shown or not (which phone).
5. Battery: mA over 30 minutes, against the same song played from the
   card.
6. Route B: command round trip docked and on Wi-Fi; Now correct after the
   relay reconnects; cover time.

## The first slice

Route A's smallest useful version: the X51v as a Bluetooth speaker for the
owner's phone. SBC only, A2DP sink with the jitter buffer and drift
correction, AVRCP controller pass-through (play, pause, next, previous)
and AVRCP 1.3's title, artist and status on Music's Now page, "Use as a
speaker" in Settings. Covers, AAC and Route B follow. The order inside the
slice: the SBC decoder first (testable on the PC against FFmpeg, nothing
waits on the device), then AVDTP's sink side and the receive path (tested
against our own source in the emulator's Bluetooth loop), then AVRCP's
controller, then one device run with the owner's phone (after the kit:
the owner's no-new-tests rule until multitasking is done).

## Sources

- [Spotify Soloist overview](https://developer.spotify.com/documentation/soloist), [its GitHub README](https://github.com/spotify/soloist), [the launch post](https://developer.spotify.com/blog/2026-08-13-introducing-spotify-soloist)
- [Soloist WebSocket API](https://developer.spotify.com/personal/documentation/soloist/reference/websocket-api), [Soloist command line](https://developer.spotify.com/personal/documentation/soloist/reference/command-line)
- [Spotify Developer Terms](https://developer.spotify.com/personal/documentation/terms)
- Our stack: `services/bt/src/{avdtp,a2dp,avrcp,coex,sdp,obex}.rs`, `services/sbc`, docs/hw/bluetooth.md
