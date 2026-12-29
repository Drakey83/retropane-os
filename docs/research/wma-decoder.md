# WMA on the Axim: what may be used (R719, for the user)

2026-12-25. The pick was to have Windows Media films play on the Axim with
picture and sound (decision 24, C). Their sound is Windows Media Audio. This
page is the check the user asked for **before any WMA code**, written before
it; what came of it is at the end. It is not legal advice.

## In plain words

Microsoft never published how WMA works, as far as we can find. Others
worked it out more than 20 years ago, and their free decoder may be used in
a GPL project like ours if we keep their credit and license notice. The one
patent we found that names WMA is expired. We can't show that no other
patent remains, only that it is unlikely for the ordinary kind of WMA.

## Which WMA

| Kind (number in the file) | Where it is met | This page |
|---|---|---|
| WMA 1 and 2, "Standard" (`0x160`, `0x161`) | Most WMA songs and WMV films (from experience, not counted) | **Proposed** |
| WMA Pro (`0x162`), Lossless (`0x163`), Voice (`0xA`) | Rarer; each is another format | Not proposed here; Pro and Lossless were added on 2026-12-27 (the end of this page) |

## The sources

| Source | What it holds | License | Use |
|---|---|---|---|
| FFmpeg `wmadec.c`, `wmadata.h` | The whole decoder for WMA 1 and 2, and its tables | LGPL 2.1 or later (read in both files' headers) | Yes, with notice |
| Rockbox `libwma` | FFmpeg's, turned into whole-number arithmetic for small ARM chips; a developer reported (2007) | From FFmpeg's; its own headers **not read** | Not used |
| MultimediaWiki, "Windows Media Audio" | Loose notes: the header's flags, frame lengths, table sizes. Not enough to build from | Terms not checked | Facts only |
| Microsoft | Its programs only | Closed | Nothing. Windows' own decoder on the PC checks our output, as R719's tool does |

**Against our license (GPL 2.0 or later).** LGPL 2.1's section 3 lets a copy
be taken under the ordinary GPL, version 2 or later, so FFmpeg's code and
tables may be part of RetroPane. The duties: keep their copyright line, say
what we changed, and publish our source, which we do anyway.

## What would be copied, and what only learned

- **Copied: the tables** (the sound's code tables, band edges and one
  codebook). They are facts of the format, can't be worked out from
  anything public, and we know them only from FFmpeg. Marked as theirs.
- **Learned: how the decoder works.** We would write our own, in Rust and
  whole-number arithmetic, on the transform the Music app already has
  (`lib/mdct`). Whoever writes it has read theirs, so we would treat it as
  built on theirs: their copyright line and ours, both under the GPL. We
  would not call it clean-room.
- **Never:** Microsoft's code, or anything taken from Windows Mobile's files
  (CLEANROOM.md).

## Patents

- "Error resilient windows media audio coding" (US 7,158,539) and "Scalable
  audio coder and decoder" (US 6,115,689), both Microsoft's: Google Patents
  shows both as expired. Google says its status is not a legal finding.
- WMA 1 and 2 date from around 1999 (from memory, to be confirmed). A US
  patent lasts about 20 years from filing and must be filed within a year of
  the thing being public, so one on the format itself should have ended
  around 2020, with some years added in single cases. **That is reasoning,
  not a search of every patent.**
- WMA Pro is newer, with later patents (one we found dates from 2004). One
  more reason to leave it out.
- FFmpeg has shipped its decoder for over 20 years. We have not looked for
  any claim made against it.

## What it would cost

Not measured. Rockbox's figure, on another ARM chip, suggests well under a
tenth of the Axim's 624 MHz. Bytes and RAM are reported before it goes in a
kit; kit 20's size stays the ceiling.

## The choices

- **A. Our own decoder, FFmpeg's tables and its credit (Claude's pick).**
  Smallest and fastest, fits the Music app's own parts, and gives both WMV
  films their sound and Music its WMA songs.
- **B. Rockbox's decoder carried over as it is.** Works sooner, but it is C
  beside our Rust, brings its own transform, and reads untrusted files with
  code we did not write.
- **C. No WMA on the Axim.** WMV films then need LegacySync or play silent.

**How it would be proved:** test sounds we generate ourselves, encoded by
Windows and by FFmpeg, decoded by ours and held against both; damaged files
by the thousand on the PC; then the X51v, for speed and by ear.

## Decided: A (2026-12-25)

Our own decoder in Rust, FFmpeg's tables with their copyright line and
notice, WMA 1 and 2 only. Voice says why it can't play.
It comes after the MPEG-2 player.

## Checked before the code

- **The file around it (ASF): not from Microsoft's description.** WMA and
  WMV files are ASF. Microsoft's description of it comes with a license
  agreement; a search's extract of it says that having the document gives no
  license, and Wikipedia says implementing under it bars giving out source.
  We publish ours. So that document is **not opened or used**. Our reader is
  written from FFmpeg's (`asfdec_f.c`, LGPL 2.1 or later, read in its header)
  on the same terms as the decoder: its copyright line (Fabrice Bellard,
  2000 and 2001) and notice kept.
- **ASF's patent:** "Active stream format for holding multiple media
  streams" (US 6,041,345) shows as expired on Google Patents. It matters
  because Microsoft did once object to a free program reading ASF
  (VirtualDub, as Wikipedia tells it).
- **WMA 2's date:** 1999 (Wikipedia; Microsoft announced Windows Media
  Technologies 4, which brought WMA, on 17 August 1999). The month of WMA 2
  is not confirmed. The reasoning under "Patents" stands.
- **Rockbox's headers:** not read (the copy found did not open). Its code is
  not used, so nothing waits on them; they are read first if it ever is.

Read 2026-12-25: [FFmpeg wmadec.c](https://ffmpeg.org/doxygen/trunk/wmadec_8c_source.html),
[wmadata.h](https://ffmpeg.org/doxygen/trunk/wmadata_8h_source.html),
[MultimediaWiki](https://wiki.multimedia.cx/index.php/Windows_Media_Audio),
[LGPL 2.1](https://spdx.org/licenses/LGPL-2.1.html),
[US 7,158,539](https://patents.google.com/patent/US7158539B2/en),
[US 6,115,689](https://patents.google.com/patent/US6115689A/en). From search
results only: Rockbox's speed
([a developer's post](https://lists.ffmpeg.org/pipermail/ffmpeg-devel/2007-August/023411.html)),
the format numbers ([Microsoft](https://learn.microsoft.com/en-us/windows/win32/medfound/windowsmediaaudiodecoder)).
Also read: [FFmpeg asfdec_f.c](https://ffmpeg.org/doxygen/trunk/asfdec__f_8c_source.html),
[ASF on Wikipedia](https://en.wikipedia.org/wiki/Advanced_Systems_Format),
[WMA on Wikipedia](https://en.wikipedia.org/wiki/Windows_Media_Audio),
[US 6,041,345](https://patents.google.com/patent/US6041345A/en).

## Written (2026-12-25): `lib/wma`, on the PC only

Held by `tools/video/compare_wma.py` to two decoders, sample by sample. A
perfect decoder is off by 0.289 of a 16-bit step (the rounding itself).

| What | Against | Off by (RMS) |
|---|---|---|
| 8 files by Windows' own encoder, 8 to 320 kbit/s, no noise in them | Windows' decoder | 0.288 to 0.290 |
| 24 files by FFmpeg's encoder, WMA 1 and 2, 8 to 48 kHz | FFmpeg's | 0.288 to 0.290 |
| 126 made-up streams: joined packets, noise, changing blocks, both curves | FFmpeg's (2 against Windows') | within the same bounds |

**Two faults in FFmpeg's decoder, not copied.** Windows' decoder shows both:

- Songs at 16 kHz and below use an older kind of curve. FFmpeg gives a short
  block only the first part of a whole frame's curve; it should span the
  block. A Windows file at 8 kbit/s: FFmpeg's reading is 1,746 steps off
  Windows, ours 0.290.
- WMA 1 at rates with no noise in it: FFmpeg reads the curve three lines off.
  One stream: FFmpeg 21.6 steps off Windows, ours 0.289.

**Left as they are.** The noise's random values are not Windows' (as loud,
to within a decibel or so a band). Windows leaves out the very last line WMA
1 may send; ours plays it. Songs of WMA 1 by Windows' own encoder were not
to be had: today's Windows writes only 2. Not tried on the X51v: speed there
and how it sounds are open.

**In the Music app (2026-12-25, PC tests only).** `.wma` songs are listed by
their own tags, length and cover and play sample for sample as the decoder
alone gives them, however the file is read. A seek lands within two packets
of the place asked for and on the very sample it says: a packet's time,
rounded to a frame, is its first whole frame's, and that frame alone is
dropped. Cost: 29,424 bytes in the decode program and 656 of its memory
(the work is in the block all decoders share). The X51v's decoder bench has
a WMA song (`wma2_64k`) for its next run.

## Pro and Lossless (2026-12-27)

The request was for every popular kind of film and song, and for all that
the X51v's own player takes. Both decoders are read from FFmpeg's
(`wmaprodec.c`, `wmalosslessdec.c` of release 7.1, LGPL, notices kept), none
of it from Microsoft's specification, and they are one commit apart from the
rest, so they can be left out alone. No patent search was made for these
two: the check above is of WMA 1 and 2 only. ADR-0042 B11 and B12 have how
they are built.

| What was compared | With | Result |
|---|---|---|
| 7 Pro songs by Windows' encoder, 48 to 440 kbit/s | FFmpeg's decoder | 0.289 of a step on average (rounding alone), 0.84 at worst |
| 3 Lossless songs by Windows' encoder, 16 and 24 bits | The sound they were made from | every sample the same |

Refused in words: more than two channels, over 48 kHz. Not tried on the
X51v: speed there and how they sound are open. The songs are made by
`tools/video/wma_encode.cpp`, which asks Windows for them; Pro's tables are
written out by `tools/video/gen_wmapro.py`.
