# The music player: research before the build (R708, 2026-12-11)

The owner, 2026-12-11: "actually build a music player app/widget for classic
and make it look cool with animations, so we can test out bluetooth sound
outside of games". R708's order (Claude's call, the owner's delegation
2026-11-30): this page (what WM, Android and Linux do), then mock-ups of both
looks and the Classic widget for the owner's pick, then our decoder, then the
app, the widget and the motion at 60 fps, with Bluetooth's sound (R699)
proved through it. The player is Pages' Music page (`apps/home`, its sheet
`docs/design/pages-rule0.md`, rows 20-21 and 44-48), not a new program.

## What the owner's music is

Counted in `local/` (file types only, the songs stay local): 27 MP3 and 23
WMA. Both have to play. (The 2,599 WAV files there are test captures.)

## Windows Media Player 10 Mobile (the X51v's own player)

Shipped with Windows Mobile 5.0 (Microsoft's announcement, 2005-05-10) and
documented in the WMP Mobile pages of Microsoft's archive:

- **Formats**: WMA, WMV and MP3 ("Formats supported by Windows Media Player
  Mobile", cc907938).
- **Library**: music by artist, album, genre and all music; a Now Playing
  list; playlists and song ratings synced from the PC; on WM5, 5-star
  ratings set on the device and synced back.
- **Playback screen**: skinnable (`.skn`, the 10 Mobile release added
  button functions and an album-art element; the WM5 release a ratings
  element and the maker's default skin, "About Compatibility" table).
- **Bluetooth**: WM5 added Bluetooth audio out for native and DirectShow
  content (the release notes).
- **Locking**: WM5 keeps the device from locking during playback.
- **Controls**: play, pause, next, previous, seek bar, volume, shuffle,
  repeat (rows 47-48 of the sheet). The X51v's hardware keys during
  playback are not in the documents found: to read from WM on the X51v
  itself (R708's parity step, the owner's X51v when he is at it), not
  guessed.

## Android (media3 / ExoPlayer, MediaSession)

- **Gapless**: MP3's encoder delay and padding read from the Xing/LAME
  "Info" header, so an album's tracks join without a click (media3 release
  notes); reported broken on some devices across releases (ExoPlayer
  issue 7182 and its siblings): gapless is a decoder-and-buffer property
  to test, not a flag.
- **Audio focus**: a player that loses focus to a call must take it back
  when the user presses play again (ExoPlayer issue: it waited forever for
  focus another app never released). Ours: Game Mode and the chime are the
  only other sound users; the player pauses for a game and resumes only by
  the user.
- **"Becoming noisy"**: playback pauses when the headset goes (Android's
  ACTION_AUDIO_BECOMING_NOISY). Ours: the A2DP link dropping pauses, never
  falls through to the speaker at full volume.
- **MediaSession**: one session the lock screen, headset buttons and
  widgets all talk to. Ours: one player state in the shell that the page,
  the Classic widget, the standby face (R136) and the headset's AVRCP
  buttons (later) all read.

## Linux (MPD, libmad, Helix)

- **MPD** keeps a database of tags scanned once and updated by change, so
  the library opens at once; playback is a daemon apart from any client.
  Ours: the tags read once into a small index file on the install's own
  storage (SD install: the card; ROM install: flash, the storage rule),
  rebuilt only for files whose size or time changed.
- **libmad** decodes MP3 in fixed point (a 28-bit fraction in 32-bit
  words, 64-bit accumulations).
- **RealNetworks Helix MP3** is fixed point for 32-bit cores and assumes a
  32x32 -> 64 multiply (its notes: ARM assembly wanted for DCT32 and the
  polyphase filter).
- **A warning from FFmpeg** (trac ticket 9764): its fixed-point MP3 decoder
  distorts low-bitrate streams on ARMv4 cores with no FPU, suspected in the
  MDCT's precision. Our test vectors include low bitrates for that reason.

## Compliance (what "correct" means for an MP3 decoder)

ISO/IEC 11172-4 classes a decoder by its output against the reference
decoder's: full accuracy (RMS difference under 2^-15 / sqrt(12), every
sample within 2^-14) or limited accuracy (RMS under about 1.4e-4); embedded
decoders reach full accuracy with about 32-bit intermediate values (the
Eilert paper, MMSP 2004). MP3 decoders are not bit-exact to each other;
R708's "bit-exact against the reference vectors" is read as: full
accuracy, measured by those RMS and peak bounds, on every vector.

## Ours, and why it beats them (rule 0)

- **The decoder, our own, fixed point on the PXA270.** ARMv5TE's SMULL and
  SMLAL give the 32x32 -> 64 multiply Helix assumes, and SMLAWx the 32x16
  one; the XScale's 40-bit accumulator (CP0) the polyphase filter's
  sums. Precision is chosen per stage by measurement against the
  compliance bounds, not copied from libmad's one Q28 everywhere: the
  IMDCT (FFmpeg's weak spot on no-FPU ARM) gets the most bits.
- **The reference on the PC is Windows' own decoder.** Media Foundation
  decodes MP3 and WMA on the owner's PC with nothing downloaded; a small
  xtask step writes its PCM for the test vectors (our own encoded test
  tones, every bitrate and mode, and the owner's files for local checks
  only), and our decoder's output is held to the compliance bounds against
  it.
- **WMA.** Its format has no public specification. Claude's call (the
  owner's delegation 2026-11-30): MP3 is built first; WMA files are
  converted on the PC as they are copied (Media Foundation decodes them;
  stored as MP3 at the file's own bitrate or higher, the tags kept), so
  every song the owner has plays from day one with no WMA decoder on the
  device. An on-device WMA decoder is a later step, its own research page
  first (R719).
- **Power.** WMP Mobile decodes on the CPU at full clock. Ours decodes in
  bursts into a large ring (seconds of PCM) and idles between them, so the
  CPU can sit in a low clock most of the time (ADR-0031's clocks; the
  battery rule: at least as good as WM). Measured on battery beside WM.
- **Gapless and no gaps under load.** The ring is filled ahead by seconds,
  so a page picture's drawing (R712's 911 ms) or an app opening never
  starves the sound; tracks join from the LAME header's delay and padding.
- **One player, every face**: the page, the Classic widget and the
  standby face read one state; motion at 60 fps (the animation rule), the
  look the owner picks from the mock-ups.

## Steps

1. This page. *(2026-12-11)*
2. Mock-ups: the playing screen in both looks and the Classic widget,
   several each, for the owner's pick (the look is his).
   *(2026-12-12: drawn by the image's own 2D code, `xtask/src/music_mockups.rs`,
   sheet `docs/design/mockups/music/music-sheet.jpg`: M1 Record (the
   song a record whose ring is its progress), M2 Meters (the sound's 32
   bands with peak caps), M3 Library first (the player a card over the
   list), W1 and W2 Classic's large and small widgets; light and dark.
   The meters' numbers are the MP3's own subbands, so they cost no FFT.)*
   *(2026-12-12, the owner on the first sheet: "what about album covers
   and I was kinda hoping for a record turning animation"; "realistic
   vista xp looking animation app"; then, of A2's first draft: "I like
   the layout of this but more realistic looking and more vista looking
   (research aero) animated and the record cover on that box. make the
   record move or maybe even add a needle". **The layout is picked: A2,
   Glass stage.** Redrawn to Aero's own rules (see "The look" below):
   the song's sleeve on glass with its reflection, the record sliding
   out of the sleeve's mouth and turning, a tonearm whose place is the
   song's progress, lit-glass meters, orb keys on black glass; films of
   it. A1 (a whole turntable) is beside it. Then, of the redraw: "redo
   that and make it more like vista aero/ realistic style, I like the
   layout but not the look, give me mockups to choose from". Four
   treatments of the same layout and motion, each drawn by the kit's own
   code in both looks (`music-choices.jpg`; six frames of each film in
   `music-a2-*-film.jpg`, the films themselves made into
   `target/music-films` by `tools/mockups/music_sheet.py`): 1 black
   glass (the card's own Aero glass, a black-glass transport, as Vista's
   Media Player 11); 2 Media Center blue (a deep blue hall with two
   sweeps of light and a glossy floor, a blue glass transport); 3 silver
   and chrome (a white studio, a chrome transport, silver side keys);
   4 hi-fi shelf (a charcoal wall under a warm lamp, a walnut shelf,
   brushed aluminum, green-amber-red lamp meters, an amber key).
   **The owner's pick, 2026-12-12: 1, black glass** ("like black
   glass"). The other three stay on the sheet as the record of what
   was offered; the app is built to treatment 1.)*
3. `xtask music-ref`: Media Foundation's PCM for the test vectors; our
   encoded test tones at 32-320 kbit/s, mono, joint and full stereo.
4. `rp-mp3`: the frame parser, Huffman, requantize, stereo, IMDCT,
   synthesis; host tests against step 3 within the compliance bounds;
   its CPU per second of sound measured on the X51v.
   *(2026-12-12: `services/mp3` (since 2026-12-12 `kernel/mp3`: a dependency-free codec the boot images measure sits with rp-lz4 and rp-crypto, the layering's lowest place for it) begun: frames found past ID3v2 tags and
   taken only when the next frame's header agrees, every header field
   and reserved value, MPEG-1, 2 and 2.5, the side information (long,
   short and mixed blocks) and the bit reservoir, four host tests built
   from the probe's own frame layout; 06a2c3f7 added MPEG-1's scale
   factors (long, short, mixed, granule 1's reuse), c2342f82 MPEG-2's;
   then the Huffman tables, generated by `tools/music/gen_huffman.py`
   from two public decoders' copies read as data (pdmp3, public domain;
   puremp3, MIT; kept in local/music-src, not committed): each table
   proven a complete prefix code holding every value once, the two copies
   compared code word by code word (they agree on all 16 pair tables;
   pdmp3's index sends table 33 into table 24, so table B is built from
   the standard's own rule, which puremp3's copy matches), laid out for
   one or two reads a code word instead of a bit at a time; then the
   spectrum's regions (band edges for all nine rates from three copies,
   one FFmpeg's own binary), requantization in integers (its tables built
   by the compiler from exact integer roots), middle/side stereo, the
   short blocks' reorder, alias reduction, the IMDCT with its windows and
   overlap, and the polyphase synthesis (cosines and windows computed by
   `tools/music/gen_dsp.py`; the window D compared across three copies),
   joined in `Decoder::frame`.)*
   **2026-12-12, first sound, against FFmpeg's decoder**
   (`tools/music/compare_mp3.py`, LAME-made files, log
   local/runs/rp-mp3-vs-ffmpeg-2026-12-12.txt): all seven within 1 step
   of 65,536 everywhere, 101.1 to 105.1 dB: a 440 Hz tone (128 kbit/s),
   middle/side stereo (192), a sweep (320), transients forcing 128 short
   granules (128), mono (64), and MPEG-2 at 22.05 kHz with and without
   short blocks. Not yet covered: intensity stereo (LAME never writes it;
   such a frame's right channel above its bound comes out silent), mixed
   blocks (LAME never writes them either), Media Foundation's decode as a
   second reference, free-format streams, and the CPU per second of sound
   on the X51v (the transforms are the direct sums, before the fast ones).
   **c3aca281, the fast synthesis:** Lee's 32-point DCT and its
   symmetries (80 multiplies a time slot where the direct sum took 2,048;
   the synthesis per granule and channel from 46,080 multiplies to about
   10,700) and the IMDCT skipped for subbands that are silent, still
   within 1 step of FFmpeg on all seven files (worst 99.6 dB).
   **2026-12-12, measured on the X51v next:** the probe's benchmark suite
   (`boot/suite`, `suite::mp3`; rp-probe on the device and `cargo xtask
   perf`'s ratchet) decodes a second of LAME-made stereo at 128 kbit/s
   (`kernel/mp3/data/bench-128k.mp3`, 40 frames, 102.2 dB against
   FFmpeg), checks its PCM against the hash the PC gets (an integer
   decoder gives the X51v the same bits), then times three decodes:
   `mp3_second_128k`'s ns a run / 1.045 s of sound is the CPU's share at
   that clock. The decoder keeps a granule's spectrum in itself (19 KiB,
   held by its owner, so no stack frame holds a granule) and reorders
   short blocks a band at a time (792 bytes, not 2.3 KiB).
   **Measured on the X51v, 2026-12-12 (rp-probe, log
   local/runs/probe-mp3-2026-12-12.txt):** the PCM's hash matched the PC's
   (`check mp3_pcm OK`: the same bits); a second of sound took 164.8 ms
   at 624 MHz (`mp3_second_128k` 164,799,589 ns for 1.045 s), **15.8% of
   the CPU**, about 103 MHz' worth. Decoders hand-written for ARM9 report
   roughly a quarter of that (Helix's notes), so this is a first number to
   beat, not the design: where the time goes is next, then the hot stage
   rewritten for the XScale (its 16 x 32 multiply-accumulate, the
   synthesis's window as 16-bit pairs).
   **The IMDCT's mirrored outputs, the same night:** its 36 outputs come
   in pairs (17 - i is minus i, 35 - i is 18 + i; the short one's alike),
   so each sum now serves two (324 multiplies a long subband, not 648);
   still within 1 step of FFmpeg on all seven files, the same dB to the
   tenth. On the X51v (local/runs/probe-mp3-2026-12-12b.txt): **143.1 ms
   a second of sound, 13.7% of the CPU** (from 164.8), the PCM's check
   matched. The arithmetic counted (synthesis, IMDCT, requantization)
   comes to about a third of the 89 million cycles a second measured, and
   the device build calls no 64-bit helpers, so the rest is somewhere
   counting doesn't show: **next, a profile on the X51v by the CPU's own
   event counters** (the probe's `suite::pmu`: cycles, cache misses and
   stalls per stage) before the next rewrite.
   **Profiled by stage on the X51v, the same night** (the decoder's own
   stage clock, `Decoder::time_with`; logs local/runs/probe-mp3-2026-12-12c
   to -f.txt): of 143.8 ms, synthesis 94.5 (its matrix alone 65.0), IMDCT
   34.0, Huffman 5.2, stereo and alias 4.2, requantization 3.5. Two ideas
   tried and measured: the synthesis ring kept twice over to drop its wrap
   (no gain, 93.3: not kept), and **the DCT in 32 bits** (one function per
   size, fixed arrays; Q23 inputs clamped at 4.0, safe by the bound worked
   from each value's exact linear form, 50.7 times the input at most):
   **the matrix 65.0 -> 15.3 ms, a second of sound 94.5 ms, 9.0% of the
   CPU**. Its accuracy against FFmpeg: 0.06-0.12 of a 16-bit step RMS
   (the 64-bit one 0.04-0.11; ISO 11172-4's full accuracy is under
   0.289), at most 1 step on all seven files. Then **the IMDCT as one
   multiply-accumulate a term** (its cosines in Q28, made by the compiler
   from the Q30 tables, so a whole sum fits 64 bits for any input:
   11.76 x 2^31 x 2^28 = 2^62.6): 34.0 -> 24.9 ms, **a second of sound
   85.3 ms, 8.2% of the CPU** (local/runs/probe-mp3-2026-12-12g.txt), the
   same accuracy to a thousandth of a step. Its full-scale test found the
   short windows' overlap and the frequency inversion wrapping at i32's
   ends (a click where a clip belongs): both saturate now. Next by the
   profile: the window (30 ms), then the IMDCT's own fast form.
5. The player in Pages and the Classic widget; the ring, Bluetooth (A2DP's
   rate control from R699) and the speaker.
   *(2026-12-12: the engine begun, `shell/today/src/music.rs`: a song's
   bytes in as the loop reads them from the card (a window of 8 KiB, a
   tag at the start stepped over unread), its samples out as the sound's
   road asks; three host tests on the decoder's own sample file (in
   pieces it is the song whole; a 300 KB tag; junk, a cut file, a card
   that stops).)*
   *(Later the same day: wired, for kit os-0024's test of music over
   Bluetooth. The card code knows songs (`mus`: `.mp3`; a song is found
   once and read in parts); the OS's loop has `music_pass` (one card read
   a pass when the window wants it, the blocks owed decoded and sent to
   the headset by an exact 44,100-a-second pace, a chime or a game takes
   the stream and the song holds or ends, the next song follows); the
   Music page's songs and keys send `CARDPLAY` (a number, `pause`,
   `state`) and show the song's name. The image grew 52.7 KB loaded and
   32.4 KB of zeroed RAM (the decoder lives in the OS so a song plays
   under any app). Tested on the PC only; not yet on the X51v. Still to
   build: the speaker's road, songs at other rates than 44,100 Hz (said
   in the log and passed by today), the volume keys (5% of full scale
   until then, the test rule), seeking, the picked look with its motion,
   the Classic widget, the covers (step 7), and one open-file handle so
   a read does not look its name up again (the log's "longest read" line
   says what that costs).)*
6. WMA converted on copy (R719).
7. Album covers (R749, the owner 2026-12-12: "add a way to populate the
   album covers if they aren't already populated, make this a legitimate
   part of the app as I want this part to work well"). See "Covers" below.

## The look (A2, the owner's pick; Aero researched 2026-12-12)

What Aero is, from Microsoft's own words for it (authentic, energetic,
reflective, open) and its guidelines: glass that is translucent with the
world blurred behind it, kept light so the content leads; light effects
that are subtle; depth from gradients, shadows, highlights and
reflections; motion that behaves as real things do. Our design language
already fixes the lamp at the top left, the bright rim, the sheen, the
gel key's hard line and the blue glow of what is chosen
(docs/design/design-language.md).

- **Windows Media Player 11 on Vista** (the finding): the cover flat in
  the Aero frame, the transport in the bottom middle, a round play key.
  Nothing on it is an object; nothing moves but the seek bar and the
  visualization.
- **Ours:** the rules applied to the thing itself. The sleeve is card
  under a laminate (the lamp's reflection a curved pane across it, a
  mouth at its right edge); the record is vinyl (grooves, the gaps
  between songs, two glints that stay where the lamp is while the label
  goes round); both stand on glass and reflect in it; the tonearm is a
  chromed tube with its shadow; the meters are lit tubes with caps and
  reflections; the keys are glass orbs on a pill of black glass.
- **Why it can run at 60 frames a second here:** every piece is a
  picture painted once (the meters' small one repainted each frame from
  the decoder's bands, about 10,000 pixels). What moves is the 3D engine
  sliding the record's quad, turning it, and swinging the arm's about
  its pivot; the processor is left to the decoder (8.2%). The mock-up
  draws the same pictures through the 2D engine, whose picture cache
  (384 KiB) the still frame overfills; the build puts them in the 3D
  engine's textures at 16 bits (about 290 KiB in all).
- **Motion (the film's 36 frames are its storyboard):** a song starts:
  the record eases out of the sleeve (0.8 s, ease-out), begins to turn
  at 33 1/3 a minute, the arm swings on (0.5 s). Pause: the arm lifts
  off and the record runs down. Next: the record slides in, the sleeve
  changes, the next slides out. The needle's place is the seek bar's.

## Covers (R749)

Finding (rule 0): Windows Media Player writes `Folder.jpg` and
`AlbumArtSmall.jpg` beside the songs and looks nowhere else on the
device; Android reads the picture in the file, then a folder picture;
desktop players (MusicBrainz Picard, foobar2000) look the album up
online. Ours does all of them, in the order that costs least, and keeps
what it finds so no album is looked up twice:

1. **The picture in the song** (ID3v2's `APIC` frame, a JPEG or PNG). The
   player already steps over the tag by its length; the cover reader
   walks the tag's frames for `APIC` and reads only that picture's bytes.
2. **A picture beside the songs:** `Folder.jpg`, `cover.jpg`,
   `AlbumArt*.jpg` in the song's folder (Windows Media Player's own
   leavings work as they are).
3. **Our kept covers** on the card: `RetroPane/covers/<key>.rpc`, the
   cover already decoded and scaled to the sleeve (176 x 176, 16 bits:
   62 KiB), `key` a hash of the artist and album as tagged. A kept cover
   shows with no JPEG decode at all, so a song's sleeve is up with its
   first sound.
4. **Online, on the owner's word** (the row's FIND ONLINE, or "Find all
   missing covers" in the page's menu; never unasked: it sends the
   artist's and album's names out, so it is a thing the user does):
   MusicBrainz's search by artist and release, then the Cover Art
   Archive's `front-250` (a ready 250-pixel JPEG, about 15 KB; no
   account, no key). Over the dock it goes through the PC's relay today;
   over Wi-Fi alone it needs TLS on the X51v (R642, which waits on the
   owner's "yes, fetch rustls"). What comes back is checked as a JPEG of
   sane size before it is decoded (security.md: the network's bytes are
   never trusted), then kept as 3.
5. **By hand:** any picture on the card chosen as an album's cover (the
   Pictures page's chooser, a "Use as this album's cover" key).
6. **Until then, the made sleeve:** card in the album's own color with a
   record's ring pressed through it (`music-a2-nocover` in the sheet):
   an album never shows an empty box.

International rule: names are matched as UTF-8 as tagged; ID3v1 and
ID3v2.3's Latin-1 and UTF-16 text are converted first. Tests: tags with
a cover at the start, the middle and absent; a cover bigger than the
window; a truncated JPEG; a hostile `APIC` length; the online answer cut
short, the wrong type, and too large.

## Sources

- Microsoft, "Microsoft Releases Windows Mobile 5.0" (2005-05-10),
  news.microsoft.com.
- Microsoft, "Formats supported by Windows Media Player Mobile" (cc907938)
  and "Windows Media Player Mobile for Windows Mobile Devices" (cc907953),
  learn.microsoft.com previous versions.
- Microsoft, "About Compatibility", Windows Media Player SDK.
- Android developers, media3 release notes; ExoPlayer issue 7182.
- FFmpeg trac ticket 9764 (fixed-point MP3 on ARMv4).
- RealNetworks Helix MP3 decoder, its notes (gitee mirror).
- Eilert, Ehliar, Liu, "Using low precision floating point numbers to
  reduce memory cost for MP3 decoding", MMSP 2004.
