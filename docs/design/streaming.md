# Music streaming services (R786)

The owner, 2026-12-14: "I will want to be able to [use] music streaming
services ... like Pandora", with a rule 0 modernization. This page holds
the research, the design and the build order. Nothing is built yet.

## What Windows Mobile did (a finding, not the answer)

- Each service was its own app, with its own player, decoder and login,
  under a partner deal. Pandora's Windows Mobile app arrived in December
  2008 after two years of work, on a handful of carrier phones
  ([TechCrunch](https://techcrunch.com/2008/12/16/pandora-now-available-for-windows-mobile/amp/)).
  Slacker followed later
  ([Windows Central](https://www.windowscentral.com/review-slacker-radio)).
- Every one of those apps is dead now: when a service changed its API or
  dropped the platform, the device lost it.

## What each service allows today (checked 2026-12-14)

| Service | Way in | Notes |
| --- | --- | --- |
| Pandora | A partner API (GraphQL) by invitation only, with device certification ([developer.pandora.com](https://developer.pandora.com/docs/getting-started/becoming-pandora-partner)) | No open way in. The old JSON API that unofficial players use runs on partner keys taken from old devices, against Pandora's terms: **not built** (security and the owner's name stay clean). |
| Spotify | Spotify Connect: the device appears as a speaker in the owner's Spotify app, the phone browses and the device fetches and plays. Open receivers exist (librespot, Rust, MIT; go-librespot) ([librespot](https://github.com/librespot-org/librespot/releases), [go-librespot](https://github.com/devgianlu/go-librespot)) | Needs Premium. Audio is Ogg Vorbis up to 320 kbps. Spotify's own Embedded SDK is partner-only; its footprint (about 901 kB with TLS and Vorbis) shows the job fits a small device ([Spotify](https://developer.spotify.com/documentation/commercial-hardware/implementation/requirements/technical)). |
| Self-hosted (Navidrome, Jellyfin) | The OpenSubsonic API; the server transcodes to MP3 at a set bitrate per player ([Navidrome](https://www.navidrome.org/docs/usage/features/jellyfin/)) | The owner's whole library from anywhere, as MP3 we already decode. |
| Internet radio | Radio Browser: a free, open (AGPL) directory with search, countries, tags and votes ([api.radio-browser.info](https://api.radio-browser.info)) | Open URL already plays stations (R763); this adds finding them. |
| "Stations like Pandora's" | ListenBrainz LB Radio: an open API that makes a playlist from a prompt (an artist, a tag, how adventurous) ([LB Radio](https://troi.readthedocs.io/en/latest/lb_radio.html)) | Pandora's idea (a station from a seed, thumbs up and down) without Pandora's lock-in. |

## Ours (rule 0)

1. **One Music app, sources behind it.** The card, internet radio, a home
   server and Spotify are each a source feeding the same player, Up Next
   and Now Playing. Windows Mobile's way (one app per service) left a dead
   app every time a service changed; here a service that changes costs one
   source, and the look stays the one the owner kept (R770, R772).
2. **Pandora's idea, done openly: Stations.** Pick an artist or a genre;
   LB Radio makes the station, and thumbs up and down steer it. The songs
   play from the best source holding them: the card first, then a home
   server, then Spotify. Better than Pandora on the X51v: no partner key to
   lose, and it plays the owner's own files first (no data, no ads).
3. **Spotify by Connect, as a speaker.** The Axim shows in the owner's
   Spotify app like any speaker. The phone does the browsing and the X51v
   only fetches and plays, so the screen and RAM aren't spent on Spotify's
   catalogue. Our own no_std client of the Connect protocol (librespot read
   as a finding, never copied), and Vorbis decoding in integer arithmetic
   for the PXA270. To measure on the device: Vorbis 160 and 320 kbps CPU
   share at 108 MHz and above, and 802.11b throughput with headroom.
4. **The home server by OpenSubsonic.** The PC (or any Navidrome or
   Jellyfin server) transcodes to MP3 at the bitrate the Wi-Fi link holds,
   measured, not a fixed 128.
5. **Radio Browser search in Open URL.** Search by name, country or genre
   over the 8 kept stations.
6. **For a service with no open way in (Pandora itself): the dock
   bridge.** The owner's own Pandora plays in its own player on his PC, and
   the dock relay (`xtask net`) carries the sound to the X51v as a station.
   His account and Pandora's own player, so nothing breaks its terms. This
   needs the PC on: it's the fallback, not the main way.

## Waits on

- **HTTPS (R642's TLS, the owner's "yes, fetch rustls"):** every service
  above speaks HTTPS. Until that yes comes, only the dock bridge and plain
  HTTP stations work.
- Spotify needs the owner's Premium account. Its sign-in uses Spotify's
  own pairing (a code entered at spotify.com/pair), so the X51v never
  handles his password (the turnkey sign-in rule).

## Build order

1. The source interface in the Music app (the card and radio moved behind
   it, no change on screen).
2. Radio Browser search (plain HTTP mirrors exist; HTTPS once TLS is in).
3. The dock bridge (no TLS needed).
4. After the TLS yes: OpenSubsonic, then LB Radio Stations, then Spotify
   Connect (the Vorbis decoder first, measured on the X51v).
