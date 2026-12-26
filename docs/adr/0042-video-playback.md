# ADR-0042: Playing films: the 2700G draws, the sound keeps time, the display takes the decoder's own frames

- **Status:** **Accepted: Claude's call (the owner's delegation
  2026-11-30)**: the engine, the formats and their order are technical;
  the player's screen is a look and stays the owner's (R1111). He can
  reopen any rule.
- **Date:** 2026-12-25
- **Related:** ADR-0025 (the decoder's bring-up, which left this to "its
  own ADR"), ADR-0032 (the audio service), ADR-0027 (the 2700G's memory),
  ADR-0034 (the compositor), ADR-0005 (64 MB); `docs/hw/2700g.md` "The
  MVED1 video decoder", S0 to S10.

## In plain words

A film is a file with pictures and sound mixed together. The CPU reads it
and works out what each block of a picture is; the 2700G's own video
decoder does the arithmetic and writes the picture into its memory; and
the display shows that same memory. No picture is ever copied by the CPU.

## What others do

| | The way | What it costs here |
|---|---|---|
| Dell's library (Windows Media Player 10) | Polls one queue 100 times, then sleeps 1 ms; decoder and player wait for each other | Idle CPU inside every picture |
| TCPMP, the best player of its day on this device | The CPU transforms and predicts, or its 2700G plug-in feeds the same unit; rotated and scaled by the CPU or an overlay | Most of a 520 MHz core for 320 x 240 |
| FFmpeg and the desktop players | A table of 64 coefficients a block, a thread a stage, pictures and packets counted in dozens; an MP4's tables all in memory | Megabytes, and passes over the same data |

## Decision

1. **Formats.** MPEG-4 Part 2 first (Xvid, DivX, FFmpeg's `mpeg4`, 3GP's
   simple profile), in AVI and MP4, with MP3, AAC or PCM sound: the unit's
   transform and half-pixel filter are MPEG's exactly, and it is what the
   device's owners' films are in. MPEG-2 and WMV9 are within the unit's
   reach (ADR-0025) and come after. H.264 is not: its transform and
   filters are none of the unit's, so LegacySync converts such a film on
   the PC.
2. **The parser writes the unit's words.** A coefficient is written once,
   as the word the decoder takes (`lib/mpeg4`); there is no block table.
   Quarter-pixel vectors and global motion are refused by name: the
   unit's quarter filter is VC-1's, and a wrong filter drifts.
3. **The display shows the decoder's frames as they are.** Side by side
   chroma goes on the video plane with `VUBASE` bit 31 clear (run
   night-video-mved-s9-0001: the same signature as the plane's usual
   layout). A shown frame is not drawn in until the refresh after the one
   that replaced it. A new picture is three registers, posted as one
   register load list: the chip changes them itself in the blank (run
   blend-0011), so no picture tears however busy the CPU is, and the next
   is asked for only once the last was taken.
4. **Turned by the decoder.** The panel is upright, a film lies down. The
   picture is turned in the coefficients and vectors, before it is drawn:
   a transposed block is the transposed coefficients, a mirrored one has
   its odd ones negated. No pass over the pixels exists at all.
5. **The sound is the clock** ([`play::Clock`]): the wall clock between
   the mixer's readings, pulled an eighth of the error at a time. A sound
   frame that can't be decoded gives its own length of silence
   (`services/video/src/sound.rs`), so the clock never slips.
6. **Late pictures.** A B picture that is late is passed over before it is
   parsed; an anchor is drawn and not shown; 400 ms behind, the film jumps
   to the newest key picture already read. Sound is never given up for a
   picture. A place sought shows the picture that is up at that time, not
   the key picture before it nor the next one.
7. **Memory.** The CPU's: one ring of packets (512 KB to 1 MB by the
   film's rate), a 32 KB window over the file, 64 KB of decoder,
   6 KB for the parts of an MP4's tables being read, 7.5 KB for a cut
   sound frame and its samples. All of it is lent or
   made in place: none passes over the stack. The
   2700G's: five frames at least, up to eight; a 640 x 480 one is 540 KB,
   so 2.6 to 4.2 MB of the 16 MB, given back when the film closes.
   Nothing is allocated from a number in the file.
8. **One owner.** The unit, its clock and its frames belong to the player
   while a film is open, and go back reset and unclocked.
9. **Damage.** A damaged picture always comes out whole (the missing part
   from the picture before); a stopped unit is reset and the film goes on;
   eight stops in a row end it.

## The app (2026-12-25; Claude's call, the owner's delegation 2026-11-30)

The look is the owner's (R1111: page B, full screen 1). The build is in
[videos-rule0.md](../design/videos-rule0.md); what it decides here:

10. **The engine runs behind the wall.** A film is untrusted bytes, so
    `services/film` is a user-mode program of its own (ADR-0016's rooms, as
    the music decoders and TLS are), loaded for a film and let go after it.
    It never holds a register: it hands over the decoder's words, and the
    shell checks each before the unit has it.
11. **The film's sound is the Music player's station.** Its packets, as the
    MP3, ADTS or WAV stream they make, go down the road stations use, so
    volume, headphones and headset are one path (ADR-0032). The film's
    clock is what that road says is heard.
12. **One thread shows the film**, above the shell's loop and below the
    sound, so no page's work holds a picture back; the loop alone reads the
    card.
13. **Planes.** The video plane over the screen in a window (ADR-0022); in
    full screen the video plane lowest and an ARGB4444 graphics plane over
    it, blended by the display (run blend-0016's order). While a film shows
    there is no 3D scene (ADR-0034 amendment P rule 4) and the graphics
    service's own layer is off (ADR-0030). A film's frames are pool blocks
    under a quota (ADR-0027), given back at its end and before a game.
14. **Minimized, a film is heard and not seen** (the owner, 2026-12-25;
    closed, it ends). Its sound's stream goes on; its pictures' packets are
    neither kept nor decoded; the plane, the frames and the decoder's clock
    go back until the app does, which is a seek to the moment heard.

15. **Frames are as large as the film needs** (2026-12-25, kit 20: "Not
    enough video memory is free" with a few apps open). Kit 20 gave every
    film frames for 720 x 480: 3.2 MB for a 320 x 132 film that needs 0.7.
    Now a film gets six frames of 184,320 bytes (320 x 240 either way up,
    1.1 MB); one known to be larger gets 552,960 each before it is opened,
    one that turns out larger is opened again in them where it stood, and
    they stay until the app is left. With no room for five the film says the
    memory is short; that is not kept on the card, and the next tap asks
    again. No shared graphics code changed.
16. **A film is looked at in four frames** (two anchors, one drawn, one
    shown), so its small picture is learned beside one held up when only
    five were lent. Kit 20 wanted six: the owner's first visit had room for
    five, stood there an hour and learned none.
17. **A film's video memory can't run out** (2026-12-25; the owner: "lets
    make sure that we cant run out of memory like this again"). On kit 20
    the full screen garbled the film and later films were refused. The bar
    asked the shared pool for 737,280 bytes in one piece, and the film was
    turned whether or not it got them (worked out from the log; the same
    failure forced in the emulator gave a picture the owner says his looked
    like). The pool ran low because every app opened leaves a 147,456 byte
    picture for the switcher.
    - The bar, one small frame and the register lists have a place of their
      own (`rp_vram_map::FILM`) in the 3D core's parameter memory, which
      nothing uses while a film is up. They never ask, so are never refused.
    - The 3D core can't start while a film has the video plane: its callers
      refused already, and now so does the one place every scene opens.
    - The other frames come from the pool. What can be made again gives way,
      the least missed first: Today's pages not shown, the open apps'
      pictures (the app in front's, then the one left longest ago, one at a
      time), then the ring's faces (only for a film that couldn't play
      without). They are drawn again behind Today once the film is over. An
      app put away compressed couldn't draw its own, so it keeps it.
    - A film in large frames (past 320 x 240) needs 2,764,800 bytes of the
      pool; without them it is refused as it opens, never later.
    - Shown on the PC: 40,000 films after random histories of apps, pages
      and faces all got their frames, large ones too. Each log says what
      gave way and who holds the rest.
    - The film is turned only once the bar is clear, and the page's plane is
      off before a turned picture is up. A busy 2700G, or a film with no
      layout, leaves the film on the page, which says why for 6 seconds.

## Security

A film is untrusted. Every offset is checked against the file and its box;
vectors are clamped to the unit's reach and frames to the memory given, so
no film can make the unit, a bus master, write elsewhere; damaged files run
in the host tests (6,000 rounds in `lib/mpeg4`, 240 whole films in
`services/video`).

## Proof

- **On the PC:** the unit's software twin draws 13 generated films; they
  agree with FFmpeg's (`tools/video/compare.py`).
- **In the emulator:** `rp-film` (`cargo xtask emu-mved-r618`) plays two
  films whole with the twin drawing: every picture the PC's, the real
  mixer as the clock, held up, sought in. Its strict checks found three
  faults the host tests had missed (2026-12-25): a seek one picture late,
  an AVI's seek just before a key picture, and the late-film jump firing in
  a seek's run-up; all 50 places of both test films are now tested.
- **A seek in a long film reads little** (2026-12-25; host tests on made
  two-hour files, not on the X51v). An MP4's place is worked out from its
  tables' runs: 0.17 MB read for a seek near the end where stepping through
  every sample read 2.2 MB, 1.5 MB against 3.5 with B pictures (their times
  have no long runs). An AVI's index is read once, a window at a time while
  the ring is full, and up to 96 key pictures along it are kept in 1.5 KB
  of the room the clip already has: at most 0.2 MB a seek for up to 8.2. A
  seek past what has been read so far still reads the index up to there,
  once. An MP4 whose sound lies far from its pictures is read by time, not
  by place, so neither runs dry.
- **On the X51v (2026-12-25):** `rp-mved` S9 (edges, speed, the plane) and
  S10 (ten films decoded); `rp-film` played three films with sound, all
  seven plays as they must be: every picture shown, held up and sought in.
  Its pictures were a level off the twin's here and there, which was the
  twin's transform: with the chip's own, all 18 logged ones are the PC's
  byte for byte, and a second run held all 534: every one exact. The
  one underrun some plays flag is the plane's switch-on (a third run).
  Switching it on by the chip's list at line 643 does not end it (a
  fourth run). Setting the plane up
  first and switching it on a refresh later does (a sixth image: no flag
  in seven plays). A film shown enlarged may still start with one mixed
  refresh, 17 ms. Numbers in 2700g.md
  "Whole films".
