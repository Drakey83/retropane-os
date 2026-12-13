# The Music player made modern: files, codecs, the library (R758)

The owner, kit os-0026 (2026-12-12): "music app doesnt seem to have had the
rule 0 rule used on it, it seems the same but with fixed button ui, i was
hoping you would give it some modern codecs and make it work well with
modern files but its still just broken". This page is the rule-0 study
behind R758's build, beside [docs/research/music-player.md](../research/music-player.md)
(the MP3 player's own research, R708) and R756 (the full-screen app).

## What was broken (kit os-0026's log, the code)

- **Play refused every song** with "no headset is connected": a check in the
  player's word from before the speaker's road (fixed 2879e0f2).
- **Only MP3, only 44.1 kHz.** The card's list took `.mp3` files alone, by
  extension and ID3 tag; a song at 48 or 32 kHz was passed by (fixed for MP3
  at every rate, 1ef1fadb). FLAC, M4A/AAC, Ogg, Opus, WAV never listed.
- **WMA**: no decoder and no conversion (R719, open since 2026-12-11). The
  "23 of the owner's 50 songs" first counted were Windows Mobile's own
  system sounds and the MP3s Half-Life's music (corrected 2026-12-13); the
  card holds no WMA, but WMA was WMP's own format, so it has to play.

## What the others do (findings, not answers)

| Player | Decodes | How |
|---|---|---|
| Windows Media Player 10 Mobile (the X51v's own) | WMA, MP3 (WMV video) | DirectShow filters on the CPU; no AAC, FLAC or Ogg without third-party filters |
| Rockbox (iPods, iRivers: ARM7TDMI and ColdFire at 30-80 MHz, the closest kin to the PXA270) | MP3, AAC-LC/HE in MP4, FLAC, ALAC, Vorbis, Opus, WavPack, WAV, WMA (reverse-engineered) and more | each codec a fixed-point overlay loaded per song; its codec-performance page puts FLAC and WAV cheapest, MP3 and AAC-LC next, Vorbis and Opus dearest (figures per target, to be re-measured on ours) |
| iPod / iTunes | AAC (M4A), ALAC, MP3, WAV, AIFF | hardware-assisted decoders; the library from the tags, kept in a database |
| Android (media3) | AAC, FLAC, Opus, Vorbis, MP3, WAV, ALAC | platform codecs; the container read by extractors (MP4, Ogg, FLAC, WAV, MP3) |
| Linux (MPD + libraries) | whatever ffmpeg, libFLAC, Tremor, faad do | a tag database scanned once, updated on change |

What modern files are: FLAC for lossless rips and downloads (Bandcamp, CD
rips), AAC in M4A for iTunes purchases and most phones' rips, Opus and
Vorbis in Ogg for open sources, MP3 still everywhere; rates of 44.1 and 48
kHz (some 88.2, 96 kHz hi-res), 16 and 24 bits; cover art inside the file
(FLAC's PICTURE block, MP4's `covr`, ID3's APIC, Ogg's
METADATA_BLOCK_PICTURE).

## Ours, and why it beats them

- **One engine, many sources.** The player's engine pulls samples from a
  source by the sound road's demand (music.rs, R708); a source is a
  container read a window at a time from the card, its codec beside it.
  Every source gives stereo 16-bit frames at its own rate; one stage after
  it converts to 44.1 kHz with the mixer's measured windowed sinc
  (`rp_audio::resample`, built 1ef1fadb), so the speaker and a headset hear
  every file the same, where WM's mixer converted linearly.
- **Our own fixed-point decoders, each tested against an independent
  decoder** (ffmpeg's, on the PC, as rp-sbc is: `tools/sbc/check.py`), on our
  own encoded tones: nothing downloaded to the device, no float on a CPU with
  no FPU. The order is by what the owner's and today's libraries hold and by
  cost:
  1. **WAV** (PCM 8/16/24-bit, any rate): no codec; 24-bit taken to 16 with
     TPDF dither, where a truncation leaves distortion on quiet passages.
  2. **FLAC** (16 and 24 bit, every block size the subset allows): small
     (rice-coded residuals over fixed or LPC predictors), the cheapest
     lossless; its tags (Vorbis comments) and its PICTURE for the cover.
  3. **AAC-LC in M4A** (iTunes): the MP4 container's sample table read
     a window at a time (no whole-file index in RAM), the decoder ours;
     tags from `ilst`, the cover from `covr`.
  4. **Vorbis in Ogg**, then **Opus**: the dearest; built after AAC, each
     measured on the device before it ships.
  5. **WMA**: no public specification. WMA songs are converted on the PC
     (`tools/music/wma_to_flac.py`: Windows' own Media Foundation decodes
     them, nothing downloaded; FLAC exact to that decode, tags and cover
     kept: R719), so they play without a WMA decoder on the device.
- **The library reads every container's tags**, so Albums and Songs (R756)
  list every file by its title, artist and album, never its file name.
- **Gapless** (the research page's rule): FLAC and WAV are gapless by
  nature; MP3 from the LAME header, AAC from MP4's edit list, as each lands.
- **Power**: decoding in bursts into the ring, idling between, as R708's
  plan; each codec's CPU share measured on the X51v before it ships (the
  battery rule: at least as good as WM).

## Steps (R758)

1. Every rate for MP3 (built 1ef1fadb).
2. The source split: the engine takes a source; MP3 the first.
3. WAV, then FLAC, with their tags and covers; the card's list takes
   `.wav` and `.flac`.
4. M4A/AAC-LC; then Ogg Vorbis; then Opus.
5. WMA converted on copy (R719, built: `tools/music/wma_to_flac.py`).
6. Each on the device: CPU share at our clock, beside WM's for MP3.

## Measured on the X51v (step 6, 2026-12-13)

The probe's codec bench (`boot/suite/src/codecs.rs`, run by `rp-probe`,
log `local/runs/probe-codecs.txt`): each committed fixture decoded whole,
the containers walked as the player walks them, its PCM hash checked
against the PC's (every codec matched once AAC's per-stream seed was fixed,
11522aa9), timed at 624 MHz. The share is decode time over the music's own
length:

| Codec (fixture) | Share at 624 MHz | At 208 MHz (upper bound) |
|---|---|---|
| FLAC 48 kHz stereo | 2.1% | 6% |
| MP3 128 kbit/s | 8.5% | 25% |
| Opus SILK 24 kbit/s | 11% | 33% |
| AAC-LC 44.1 kHz | 17% | 51% |
| Vorbis q3 | 17% | 51% |
| Opus CELT 128 kbit/s | 27% | 81% |
| Opus hybrid 32 kbit/s | 28% | 83% |
| HE-AAC 44.1 kHz | 44% | 132% |

What it decided: the standby face's 208 MHz clock holds only while no song
is playing, or the song is MP3, FLAC or WAV (`Player::light`); every other
codec keeps turbo on standby (11522aa9). WM's own MP3 share beside ours is
still to measure (its player on the same song, R758).
