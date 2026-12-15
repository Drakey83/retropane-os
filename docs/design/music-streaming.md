# Music streaming (R786)

The owner, 2026-12-14: "I will want to be able to [use] music streaming
services ... like Pandora", with a rule 0 modernization. Researched
2026-12-14 (sources at the end); this page is the plan, built in the order
under "Steps".

## What Windows Mobile had (findings)

| App | What it did | Where it went |
|---|---|---|
| Pocket Tunes (Deluxe) | Shoutcast and RTSP internet radio, aacPlus v1/v2, MP3, AAC, WMA | Gone with Palm and WM |
| Slacker | Personalised stations, cached to the card to play offline | Became LiveXLive / LiveOne; royalty suits in 2024-25 |
| SPB Radio, Resco Pocket Radio | Internet radio directories and players | Gone |
| Pandora (on some WM phones) | Personalised stations | Still a service; no public API |

The lesson: the radio players survived as an idea (a station directory
plus a decoder); the services with accounts lived only as long as their
own apps were allowed on the platform.

## What each service allows today (findings)

- **Pandora:** no public API. Its developer program is by partner
  invitation only, and it says it does not license itself to other apps.
  Community clients (pianobar, pydora, a Rust crate) use reverse-engineered
  JSON and REST endpoints. Using them breaks its terms; not built.
- **Spotify:** Spotify Connect on a device needs the Embedded SDK, a signed
  license and distribution agreement, certification in Spotify's test tool,
  and a registered brand and model; a hardware partner may not use the Web
  API. librespot (open source) works with Premium only, and its own README
  says connecting this way is "probably forbidden". Not built.
- **Tidal, Deezer, Apple Music, YouTube Music:** no open full-track
  playback for third-party devices (Tidal is ending third-party
  integrations such as Plex's).
- **Self-hosted (OpenSubsonic: Navidrome, Gonic, Airsonic; Jellyfin):** an
  open, documented API, the de facto standard for self-hosted music
  clients; the server transcodes on the fly per player (MP3 or Opus at a
  chosen bitrate). Navidrome also answers part of Jellyfin's API.
- **Internet radio (radio-browser.info):** a free, open-source directory
  of stations, mirrored on several servers found by a DNS lookup
  (`all.api.radio-browser.info`), searchable by country, language, tag and
  codec; usable in any software, and its data may be mirrored.

## What the X51v can carry and decode (ours, measured where noted)

- **Decoders we have:** MP3, AAC-LC and HE-AAC (aacPlus, SBR: C120,
  1e53b4a1, proven against FFmpeg), Vorbis, Opus, FLAC, ALAC (`lib/`).
- **The link:** 802.11b, a few Mbit/s in practice, so even 320 kbit/s is
  far below the link. The radio already plays stations over Wi-Fi
  (`shell/player/src/stream.rs`, the station's sound kept through a busy
  loop by the sound thread, R779 M4b).
- **TLS:** most services and many stations are HTTPS only. R642 (rustls
  over our own `rp-crypto` primitives) is what opens them, on the owner's
  "yes, fetch rustls"; docked, the PC's relay can carry HTTPS meanwhile.

## Ours (rule 0)

What Windows Mobile did, one app per service, depended on each service
letting that app exist. Today the services that allow devices at all
allow only licensed partners. So ours doesn't chase each service's API;
it takes the three routes that are open, legal and lasting:

1. *(Dropped by the owner, 2026-12-14: not to be built; streaming comes through the home hub, legacysync-hub.md H3.)* **Play from your phone (Bluetooth A2DP sink + AVRCP):** the X51v
   becomes a Bluetooth speaker for the owner's phone. Every service the
   phone has (Pandora, Spotify, Apple Music, anything) plays through the
   X51v's speaker or its headset, with the song's title, artist and cover
   from AVRCP (cover art over AVRCP 1.6's BIP) on Music's Now page, and
   Music's keys and the hardware buttons sending play, pause, next and
   back. No account, no API key, no terms broken, and nothing to break
   when a service changes its app. We already have Bluetooth audio the
   other way (A2DP source to a headset, R765), and SBC decode is light
   work for the PXA270.
2. **Your own library anywhere (OpenSubsonic client):** Music browses and
   plays an OpenSubsonic server (Navidrome on the owner's PC, or any
   server), with covers, playlists and search, the server transcoding to
   Opus or MP3 at a rate the link and battery like, the song cache
   (`SongCache`) reading ahead so a Wi-Fi gap never stops the sound.
   Starred songs and playlists can be kept on the card to play offline
   (Slacker's caching, modernized: any song of your own, not a service's
   rental).
3. **Radio for any country (radio-browser.info):** Music's Radio page
   searches the directory by country, genre and language (the
   international rule) instead of typing a station's URL; a station's
   favicon as its cover (aacPlus stations already play whole: SBR is
   built).

Why ours wins: it gives the owner every service at once (through the
phone), his own music with no subscription (his server), and the world's
radio, without depending on any company's permission, and every piece
keeps working when a service changes its rules.

## Steps

| Step | What | Waits on |
|---|---|---|
| S1 | Radio search on radio-browser.info (HTTP; HTTPS mirrors with R642) | the Radio page's search look (the owner's sheet) |
| S2 | HE-AAC's band extension (SBR) | done: C120, 1e53b4a1 (found built while planning; rp-aac's own doc said otherwise and is corrected) |
| S3 | ~~A2DP sink and AVRCP controller: the X51v as the phone's speaker~~ | dropped by the owner, 2026-12-14 ("i dont want this built"): streaming comes through the home hub (legacysync-hub.md, H3) |
| S4 | R642 TLS (rustls on rp-crypto) | the owner's yes (given: "yes, fetch rustls") |
| S5 | OpenSubsonic client: browse, play, covers, offline stars | S4 for a server off the dock; the look (the owner's sheet) |

Each step's own rule 0 lines go in its commit. The looks (the Radio
search, "From your phone", the server's pages) are the owner's to pick,
mock-ups first (rule 5).

## Sources

- Pandora: [developer.pandora.com: support and API features](https://developer.pandora.com/docs/overview/support-and-api-features), [Pandora community: API for Pandora](https://community.pandora.com/t5/Desktop/API-for-Pandora/m-p/45013), [unofficial REST API reference](https://6xq.net/pandora-apidoc/rest)
- Spotify: [Commercial hardware: technical requirements](https://developer.spotify.com/documentation/commercial-hardware/implementation/requirements/technical), [onboarding](https://developer.spotify.com/documentation/commercial-hardware/onboarding), [librespot README](https://docs.rs/crate/librespot/0.7.1/source/README.md)
- Tidal: [Plex forum: Tidal integration ending](https://forums.plex.tv/t/tidal-integration-ending/886456?page=3)
- Self-hosted: [Navidrome: Subsonic API compatibility](https://www.navidrome.org/docs/developers/subsonic-api), [Navidrome: Jellyfin API](https://www.navidrome.org/docs/usage/features/jellyfin/), [Navidrome apps (OpenSubsonic)](https://www.navidrome.org/apps/?api=opensubsonic)
- Radio: [api.radio-browser.info](https://api.radio-browser.info)
- Windows Mobile era: [Engadget: Pocket Tunes](https://www.engadget.com/2008/12/23/pocket-tunes-plays-sweet-music/), [PR Newswire: Slacker launches Windows Mobile app](https://www.prnewswire.com/news-releases/slacker-radio-launches-windows-mobile-app-89018552.html), [Windows Central: SPB Radio](https://www.windowscentral.com/review-spb-radio), [LiveOne / SoundExchange ruling](https://hitsdailydouble.com/news&id=333344&title=SOUNDEXCHANGE-WINS-SLACKER-SUIT)
