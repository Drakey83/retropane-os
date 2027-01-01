# ADR-0042: Playing films: the 2700G draws, the sound keeps time, the display takes the decoder's own frames

- **Status:** **Accepted: Claude's call**: the engine, the formats and their
  order are technical; the player's screen is a look, decided on its own
  (R1111). The user can reopen any rule.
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

## The app (2026-12-25; Claude's call)

The look is the (R1111: page B, full screen 1). The build is in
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
14. **Minimized, a film is heard and not seen** (2026-12-25; closed, it
    ends). Its sound's stream goes on; its pictures' packets are neither
    kept nor decoded; the plane, the frames and the decoder's clock go back
    until the app does, which is a seek to the moment heard.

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
    five were lent. Kit 20 wanted six: the first visit had room for five,
    stood there an hour and learned none.
17. **A film's video memory can't run out** (2026-12-25). On kit 20 the
    full screen garbled the film and later films were refused. The bar
    asked the shared pool for 737,280 bytes in one piece, and the film was
    turned whether or not it got them (worked out from the log; the same
    failure forced in the emulator gave a picture the decision is the
    looked like). The pool ran low because every app opened leaves a
    147,456 byte picture for the switcher.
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
18. **The ring's Videos card shows the films** (2026-12-25; the pick, C2).
    The film seen last large, the next three a row each, on the OS's glass
    with a breath of the large film's color. Color and order come from the
    kept list, never from the card as it draws:
    - A film's color is the mean of its small picture, worked out once when
      that is made, brought to one brightness, nearer to gray the darker the
      film. Films kept by kits 20 and 21 get theirs when their picture is
      next read, written once. Two bytes an entry that were free.
    - Two more count when a film was seen last, so the last one is still the
      last after a restart; until now the first film begun, by name, took
      its place. A film seen again writes its entry once more.
    - The card asks for four films, not the list: the order is the player's
      (seen last, then begun, then by name), so 200 names never cross for
      four rows. It asks again when the page is come back to, and while the
      cards are still being walked or a film is being put away.
    - The large picture is made once, in the ring's program: the film, its
      shine, the dark under its words, the seek bar and the Play button in
      one 16-bit picture of 424 x 238 (202 KB) in the slot kept for a map,
      its two edge columns in slots Albums' sleeves have, its round corners
      four small marks: no slot of its own, and no clip, which would end the
      moving page in the 3D compose. A frame draws the film once, not as
      five layers. The slot taken: a dark window
      with the words on it.
    - It is made from the kept large one (decision 19), or from the small
      one where there is none.
    - On the light look's glass the tint is paler: a red film's took the
      black words to 3.8:1, a blue one's to 3.4:1 (4.5 is the least). It is
      not laid under the large picture, where nobody sees it.
    - The tint moves from one film's color to the next in 640 ms, in four
      bands down the card, one a frame: all of it at once was priced at 39 ms
      a frame, 65 with the picture moving too, a band at 11 at most. A band's
      step is under one shade of the panel's. No film, or no color yet: the
      plain glass.
    - One thing moves at a time, and one film's words never stand over
      another's picture: the film shown goes into the dark whole, its words
      and bar with it (20 ms a frame, its last 26), the list changes in the
      dark a frame later (4; both in one frame were 35), the rows' pictures
      come, the new film comes out of the dark whole (its first frame 29,
      with its copy into the 2700G's memory, then 20), the glass follows.
      The new list waits in the program meanwhile. Before 2026-12-26 the
      words changed first. Held by tests, by the 2D engine's priced rates;
      not measured on the X51v, where a frame over 16.6 ms waits for the
      next refresh: about 30 fps.
    - The rows' small pictures have round corners too, as in the picked
      picture: 32 bits a pixel in slots only other programs' pages use, no
      memory of their own, about 31 KB more of the 2700G's picture cache.
    - PLAYS TO, which today's card has and the picked picture hasn't, stands
      under the card, a scroll down; every other film is a tap away under
      ALL FILMS.
    - The three rows are 62 pixels high, not the picture's 66: the card then
      ends where the page's more-below key begins, or that key would stand
      on ALL FILMS and take its taps. The pick, 2026-12-26, beside the other
      way (rows of 66 and a large picture 34 rows shorter).
    - **Any of its films plays there** (2026-12-28, findings 11, 12 and 21;
      Claude's call). A tap on the large picture, its Play key, a row, or
      Enter on any of them starts that film on the card, on the video plane,
      in the large picture's own place; a tap or Enter there holds it and
      goes on again. Back out of the Videos app with a film going does the
      same: the ring turns to this card and the film goes on in it, never
      stopped and begun again. The full screen is the Videos app's, from its
      key.
    - The film lies on the plane, so the card draws nothing for a picture
      and turning the ring is not held up: the plane is hidden as the card
      starts to move and put on again where it comes to rest. A film held on
      the card is put away with its place when the card is left.
    - The other way was to stream the film's pictures into the card's own
      texture, as a phone's launcher does: 202 KB a picture through the 2D
      engine, 24 to 30 times a second, for the same thing seen.
    - The plane halves at most, and the card's picture is 424 x 238: a
      larger film has its edges left off there (640 x 480: two of the
      panel's rows; 854 x 480: three columns), rather than being heard and
      not seen. While a film plays there its corners are square, the plane
      having no round ones.
19. **The picture a film is left at is kept large, for one film** (2026-12-26;
    Claude's call). The small picture is 96 x 54, and the card shows it 4.4
    times as wide.
    - One film is shown large, so one picture is kept: 424 x 238 at 16 bits,
      202 KB in a file of its own on the install's card, no RAM.
    - When a film is left or minimized all its 2700G memory goes back but the
      frame on the panel. That is written in 20 strips, one a pass while
      nothing moves, then goes back too: leaving a film waits for nothing. A
      frame in the film's fixed place is copied to a lent block first, as the
      3D core writes there once the film is gone.
    - The file's name for the film is struck off before the first strip and
      written after the last: power lost between leaves none, never two
      halves. Memory wanted meanwhile (a game): none, and the small one shows.
    - The card reads it strip by strip and shows it only whole, out of the
      dark in 250 ms; the one before goes into the dark first.
    - Not a JPEG: decoding one takes about 400 KB of working memory.

20. **A drag along the bar shows the film as it goes** (2026-12-26; Claude's
    call; the user on kit 21).
    - *Found on the PC.* Every move began a whole seek, and the next move
      gave it up before its picture was up: at 6 ms a picture and a move
      each 8 ms, none in 1.5 s. A seek took up to 1,445 ms on the X51v (kit
      20's log), 16 to 118 in the emulator, whose check only tapped the bar.
      Which of the faults here the user met is not known until a log shows
      it.
    - *Others.* Phones ask for the nearest key picture during a drag and
      drop the requests that pile up (Android's `CLOSEST_SYNC`); a desktop
      player seeks at each move, or shows nothing until the lift.
    - *Ours.* A move goes to the key picture before it, one picture to draw,
      and the newest place waits until that one is up. After 150 ms at rest
      the very place comes, still held. The film is silent and still until
      the lift, then goes on from the very place, however the drag ended.
    - *The touch.* The bar's line takes the stylus over 50 rows (14 above
      the glass, and down to the times where no key is), where it had 22;
      nothing is drawn differently. A new touch never belongs to one whose
      lift was lost off the page.
    - *Logged:* `films: dragged along the bar for N ms: n pictures shown`,
      then the wait for the place it was let go at.

21. **A film without a whole index can be sought in** (2026-12-26; Claude's
    call). A film never finished, cut short or in parts over a gigabyte has
    no index, or one that ends too soon. Kit 21 then left the film where it
    was, and dropped its sound up to the place asked for: silence for as
    long as that took. Now the file's own bytes are looked at as far along
    as the time asked for, and the film goes on at the next key picture
    there, its sound with it. The time shown can be a few seconds out.
    Where nothing is found, the film and its sound go on. A head that gives
    no length has it from its other counts or the index; with none, a drag
    does nothing (it went to 0).
    - *The film had a whole index, refused* (the card's log and the file's
      own bytes, 2026-12-26). Its first entry, "7Fxx", stands for an `ix00`
      chunk; what the places count from was tried on that entry alone,
      matched nothing, and no seek worked. It is now tried on the film's
      own chunks. On the file's index four of the five jumps find the
      picture an independent reading gives; the fifth is a repeat.
    - *A search has a second at most, by the clock.* The player answers
      nothing meanwhile. The shell refuses its reads after that, and the
      film goes on from where it was; the log says how long it took. An
      index that names nothing of the film's is looked at once a film.
    - *What a wait was made of is logged* (`films: the way there`): the
      seek, the card's reads, the decoder's turns and pictures, how far
      the key picture was. Kit 21's log gave the whole wait alone.
22. **A refusal is the player's that made it** (2026-12-26; Claude's call,
    the same). A film refused is kept with the program's number
    (`call::VERSION`, 2 from kit 22) and looked at again by any other; the
    films that play keep their pictures and places. No picture in 8 s is a
    slow card, known until the next start, never kept. A tap on a refused
    film tries it again, and the page says why if it still can't play. The
    number goes up with every change of what crosses, what is taken or how
    it is judged, so an old program on the card is not taken for the new.
    A file of another kind is named by its first bytes (MKV, Windows Media,
    MPEG, Flash), and an old QuickTime film with no `ftyp` is taken.
    - *Shown by the kept list* (kit 21, read 2026-12-26): of ten films
      three are refused, each as neither AVI nor MP4; none as damaged or
      too large.
    - *A black moment is no picture.* Two of the seven that play had an all
      black small picture, two more nearly so. A look now goes on to a
      quarter, 45 and 65 hundredths of the film while fewer than a tenth of
      the pixels are lit; a dark picture kept by an earlier kit is looked
      at again once, its place kept.

23. **The full screen's bar moves by the clock, on the film's thread**
    (2026-12-26; Claude's call, the same). It moved 8 pixels whenever the
    loop came by between two refreshes, so each one missed made the way
    longer (the user on the X51v: very slow). Its place now follows the
    time: 200 ms, as it was drawn, in fewer steps if refreshes are missed.
    The film's thread, more urgent than the loop, wakes for those lines and
    begins no picture less than 2.5 ms before them. Logged: `films: the bar
    slid in in N ms, n steps, u us apart at most`.
    - *The film is held only while the bar's rows are written*
      (`filmwords::bar_pieces`). Kit 21 asked the app for them one by one
      with the film held, 33 to 116 ms each second (the log).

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

## Amendment A: MPEG-2 (2026-12-25)

- **Status:** the format is the decision (decision 14, passed on by the
  coordinating session). How it is built, below, is Claude's call.
  Interlaced pictures: A5. Nothing here is shown on the X51v yet.

**What others do.** FFmpeg and libmpeg2 parse a macroblock into a table of
64, correct its sum, transform and predict it on the CPU, then a player
scales and turns the pixels. Dell's library has no MPEG-2 at all, though
the chip's half-pixel filter and transform are MPEG's.

- **A1. The same road.** A parser of its own (`lib/mpeg2`, from ITU-T
  H.262) hands on the same macroblocks as `lib/mpeg4`, so the painter, the
  turning, the wall and the twin are used as they are. MPEG-1's pictures
  differ in a few header fields and codes and are taken by the same parser.
- **A2. The sum's correction costs one word.** MPEG-2 makes a block's
  coefficients add up to an odd number by changing the last one. The sum's
  lowest bit is kept as the words go by, and the last place is sent
  changed, so no table of 64 is needed here either.
- **A3. Files.** Program streams (`.mpg`, `.mpeg`, `.vob` that is not
  scrambled) first, transport streams (`.ts`) after. Neither has an index:
  a seek is worked out from the rate and the times in the file, then
  narrowed by reading, and never reads the film through. Scrambled discs
  are refused by name and stay refused.
- **A4. Sound.** MPEG layer II first, then AC-3. Layer II goes to the
  Music player's stream as the file has it, like MP3, and is decoded by the
  decode program with Layer III's own synthesis: no samples cross the wall
  twice, and the film's engine carries no sound decoder. A film whose sound can't
  be decoded yet says so on its row rather than playing silent unasked.
- **A5. Interlaced pictures go to the PC** (from the standing answer of
  2026-12-25, films the Axim can't play say why and stream through
  LegacySync; the user can change it). The chip predicts from single fields
  (run mved-0009), but only with the lines across the panel. Full screen
  draws the film turned (rule 4), where a field's lines are columns, and the
  chip has no mode for that. So a macroblock with field prediction or a
  field transform can't be drawn turned by the chip. Films made for the
  cinema are mostly coded whole and are not touched by this; television and
  camcorder recordings are. Until streaming works such a stream is refused
  by name (`Refused::Interlaced`), as MPEG-4's is, and its row says why.
  Before turning is called out of reach, it is measured once, when whole
  pictures play: the 2700G's 2D engine turning the finished picture. If that
  holds 30 a second, the user would rather have them on the Axim.
- **A6. Security.** As the rest of this ADR: every length, place and vector
  checked, each macroblock handed over exactly once whatever the data, and
  the parser fuzzed in its host tests before it is wired to anything.
- **A7. One ring still, a picture's pieces joined in it.** A program stream
  cuts a picture into pieces of about 2 KB with the sound between them. The
  picture under way grows at the ring's head, read once and parsed where it
  lies; the sound met before its end waits in 32 KB beside the ring. (First
  written here as two rings. Wrong for a file: it has its own order, so with
  a fixed split one ring can be full while the other starves, and the film
  stops.) A stream from the PC sends sound and pictures by separate credits,
  so there two rings are right; that is its design's.
- **A8. The first picture is due at once.** The player's clock stands until
  the first picture after an opening or a seek is up, and a picture was only
  shown once the clock reached its time: a film whose pictures begin even
  10 ms after its sound never started, an MP4 as well. The first picture
  drawn is now shown when it is whole.
- **A9. Larger frames only for the film that needs them.** Frames stay at
  552,960 bytes (720 x 480 either way up). A film that doesn't fit is shut,
  the six frames go back, six of 831,488 (PAL's 720 x 576, turned) are taken
  in their place, and it is opened again where it stood; they stay until the
  app is left. With no room for five of them the film says it is too large,
  and that is not kept on the card. *Changed 2026-12-27 (Claude's call):*
  six sizes for three. In kit 22.1 a 512 x 384 film found room for four
  frames of 552,960 bytes with everything given way that can. Dell's player
  is no guide (nothing else shares its memory). A row takes 256, 512 or 768
  bytes, so what films need falls on few sizes: 184,320, 270,336 (352 x
  288), 393,216 (to 512 either way), 491,520 (640 x 360), 552,960 and
  831,488. In that run's own memory 512 x 384 then has room for seven. *Not
  solved:* 640 x 480 and 720 x 480 have room for four there and PAL for
  three, of the five a film needs: pictures of apps put away stand between,
  which can't be drawn again. Shown on the PC only.
- **A10. A refusal is kept with what the player could play then.** Kit 20
  lists `.mpg` files and keeps "can't be played" for them; a kit that plays
  more asks each refused film again, once. Films that play keep their place
  and picture.
- **A11. AC-3 is mixed as it is read.** FFmpeg unpacks and transforms each
  of a disc's five channels, then mixes. `lib/ac3` (from ATSC A/52) puts
  each mantissa straight into the two sums the ears get, scaled once by all
  that applies to it, so a block takes two transforms, not five, and one
  more a side only while long and short blocks sound together. The bass
  channel is left out, as the standard allows for two ears; the film's own
  volume codes are followed. A frame is given in two halves of 768 samples,
  so the decode call's buffer stays 1,152, and its 11 KB of transform state
  lies in the block every sound decoder shares. E-AC-3 and DTS are not read.
- **A12. A transport packet is a piece.** FFmpeg gathers each stream's
  188-byte packets into whole pieces first. Here each packet is a piece by
  itself, joined where the picture is to lie anyway (A7), so nothing is
  copied twice, and lengths, times and seeks are the program stream's own
  code. The film is the first in the file's lists that has pictures; its
  sound the first we can play, else the first. What we can't play is named
  from the list alone (H.264, HEVC, VC-1). A recording starts at its first
  key picture; one that falls across the clock's end (26.5 hours) goes on;
  lost bytes are passed by the next three packets in step. Cameras' 192-byte
  packets too. A scrambled film says it is copy-protected, `.vob` files as
  well. Most `.ts` files hold H.264, or MPEG-2 that is interlaced or 1080
  lines high: those say why and wait for streaming.
- **Proof.** *On the PC (2026-12-25), the parser alone:* 15 generated
  streams (13 MPEG-2, 2 MPEG-1; up to 720 x 576), drawn by the twin, agree
  with FFmpeg's pictures within 3 levels a sample, no macroblock copied for
  want of data, each nearer FFmpeg's than its own two transforms are to each
  other (`tools/video/clips.py mpeg2`, `compare.py`). 12,000 damaged streams
  in the host tests give whole pictures or an error. Intra vectors kept for
  concealment, vectors in whole pixels (MPEG-1) and streams from other
  encoders are read by the standard and **not** held against anything yet.
  *Program streams, host tests:* two generated ones (MPEG-2 with B
  pictures, MPEG-1) come out of the ring byte for byte at three ring sizes,
  every picture whole and 40 ms after the last; a seek to each of their 150
  pictures lands on a key picture before it; 600 damaged files end and stay
  in the ring. *Layer II:* 11 generated sounds within 0.29 of a 16-bit step of
  FFmpeg's (the rounding's own size). *The player, host tests:* both small
  films through the engine and through the wall, each picture right and at
  its time, every seventh place sought; five films of real sizes (a DVD's
  720 x 480, PAL's 720 x 576, half width, Video CD, 640 x 480 with MP3) in
  whole `.mpg` files, within 2 levels of FFmpeg's.
  *The emulator (3c4566a7):* a generated MPEG-2 film opened from the app,
  its pictures moving and its Layer II sound heard. *AC-3, on the PC:* 21
  generated sounds, one channel to 5.1, from FFmpeg's encoder and Windows',
  within 0.3 of a 16-bit step of FFmpeg's decoder with the noise flags off
  (`compare_sound.py ac3`); two more with volume codes put in by hand, once.
  3,000 damaged frames give sound or nothing. Changes to the mask, phases
  turned over, half rates and two channels apart are read by the standard
  and **not** held against anything: no encoder here writes them. *With AC-3:* the same film with that sound, heard there; the
  decode program is 11,436 bytes larger loaded and 4,392 zeroed. *Larger frames, host
  tests alone:* the emulator's twin has no memory for them.
  *Transport streams, host tests:* one generated recording comes out byte for
  byte at three ring sizes and in a camera's packets, cut mid-group, across
  the clock's end, through the wall, and a seek to each of its 60 pictures;
  300 damaged ones end; three of real sizes, up to 720 x 576, within 2 levels
  of FFmpeg's. The emulator: a
  generated `.ts` opened from the app, moving, its AC-3 heard. No recorder's or broadcaster's own file has been tried.
  *Wanted:* the X51v (720 x 576 there first).
  Bytes added are reported at each step, against kit 20's size.

## Amendment B: Windows Media, and films streamed from the PC (2026-12-25)

His decisions 24 and 25, passed on by the coordinating session. Not built.

- **B1. Windows Media films play on the Axim, picture and sound.** The picture
  is VC-1's (SMPTE 421M), whose bicubic filter the chip has bit for bit; its
  design is amended here before its code. The sound is WMA 1 and 2, by our own
  decoder in Rust with FFmpeg's tables, their copyright line and notice kept
  (2026-12-25); Pro, Lossless and Voice are refused by name. The ASF file is
  read from what FFmpeg's reader shows, not from Microsoft's description, whose
  license is not one we can publish source under. Why, and the sources:
  [research/wma-decoder.md](../research/wma-decoder.md). The reader is `lib/asf`
  (2026-12-25), under FFmpeg's license like the files it is written from. It
  holds every frame of two generated files byte for byte against FFmpeg's
  reading. The sound's decoder is `lib/wma` (2026-12-25), under the same
  license: on the PC it is Windows' own decoder's sound to 16-bit rounding, for
  files by Windows' own encoder from 8 to 320 kbit/s. It is the Music app's too
  (R719), which plays `.wma` songs with both (2026-12-25, PC tests only): the
  packets are read where they lie in the player's window, no buffer added; a
  seek lands on the sample it says; a protected song or one of a coding that
  isn't played says why, and a queue passes over it. 29,424 bytes in the decode
  program, 656 of its memory. The films' side: the files and their sound since
  7dfd3ae0, Windows Media 7 and 8 in B5 and B7; Windows Media 9 in B6.
- **B2. Films only the PC can decode, on the Axim's own card, are streamed
  live first:** the original goes up while the converted film comes down.
  Converting once is the fallback, put to the user with the numbers if live
  stalls. The test, on the dock and on Wi-Fi, with films of the kinds: rate
  up, rate down, stalls, time to start, time to seek, CPU and RAM. It waits
  for the link's own speed test (R1135) and the user's "ready".
- **B3. The stream is a piece of its own, not a part of Videos.** A Plex app
  is planned (design/apps-and-packs.md 7b), whose server sends a converted
  stream as LegacySync does. So what plays is "packets of sound and
  pictures, from somewhere, that can be asked for a time"; where they come
  from (LegacySync's link, a web server) is behind that line. Proposed
  design: [design/film-stream.md](../design/film-stream.md).
- **B6. Windows Media Video 9's pictures (`WMV3`, Simple and Main profile)
  are made whole by the CPU in cached memory and written to the frame once**
  (2026-12-27; Claude's call). An earlier design (B4, on the night branch
  only) had the chip predict brightness; the format's smoothing then reads
  finished pictures back over a bus that gives 13.5 MB a second, and its
  color the chip can't do exactly at all. **What others do.** FFmpeg also
  uses the CPU alone, with whole pictures drawn first, smoothed after, copied
  last, and 1.5 pictures more memory. Dell's leaves the chip out for the
  whole film once its loop filter is on (`0x1000A6CC`) and copies the CPU's
  pictures into the frame; the 81 % at 320 x 240 is that road
  (docs/hw/2700g.md, "Which films Dell's decoder gives the chip"). Without
  the filter the user uses the chip, at no size limit found. **Ours:**
  - the smoothing follows the drawing half a macroblock behind, while the
    pixels are still in the cache, and gives what smoothing the finished
    picture gives; finished rows leave at once, turned as the panel is;
  - two pictures are kept, a new one drawn over the older; a B picture, which
    nothing is built on, is a band of two rows;
  - *no more RAM is taken for the pictures:* they are in the end of the 384 KB
    the film reads ahead in, 255 KB of it at 320 x 240, taken only for such a
    film; 129 KB are left to read ahead in (2 s at 500 kbit/s), 54 KB at
    352 x 288;
  - the wall gains one request, rows of pixels for one of the film's own
    frames, checked against its frames and their size as every other is.
  - *made cheaper, 2026-12-27* (R1252; the X51v's first figure was 28.9 ms a
    picture, not the 16 worked out): FFmpeg's plain code, and ours until now,
    has a multiply for every tap of every pixel. Now two pixels go through
    every step in one register, all sums fitting a half word by a number
    added first, which also makes the clamp one look for both
    (`lib/wmv9/src/motion.rs`); the filter's two ways run one after the
    other, as together they ran out of registers; two pixels rule most edges
    out before the smoothing reads eight; a turned film is turned 16 pixels at
    a time. The X51v's own code counted in the emulator on the first 21
    pictures of a 320 x 240 film: 6.20 to 4.87 million instructions a
    picture, turning it 1.00 to 0.53. The same pixels to the bit. *Not
    known:* the time on the X51v. *Next:* the processor's media unit does
    eight pixels a step; the OS never turns it on for programs (R1253); *done 2026-12-31, see below*;
  - *by the media unit, 2026-12-31* (R1253; the X51v's own counters: 47 % of the
    thread's time work, 35 % waiting on results, 12 % on instructions): the
    filters between pixels, the means and the adding of the differences take
    eight pixels a step and go straight into the picture (`hal/simd/src/film.rs`);
    the transforms go four rows at a time in 16 bits (`block.rs`) and the
    edges four pixels at a time (`edge.rs`). The whole test film's pictures are
    the same to the bit, and 10,152 made-up blocks, 60,000 transforms and 30,000
    edges. The decoder by itself, the X51v's code counted on the PC: 5.23 to
    3.07 million instructions a picture, memory writes past the cache halved.
    Which edges to smooth is told by two words a block. The way through the wall
    copies whole words, both ways (it stored a program's bytes one at a time). The shell
    lends the unit for each call (ADR-0010 rule 3), and the program uses it only
    after it has done a few blocks right. *Not known:* the time on the X51v;
  - *against the processor's limit, not Dell's figure, 2026-12-31 (later)* (R1253). The decoder was
    right first and then only trimmed; a timing model of the X51v's processor (issue and result
    latencies, branch table, both caches, the write buffer, the bus) now says where each clock goes,
    and the design follows it:
    every picture is drawn and smoothed in a band of a row and a half, and its finished lines go to
    the kept picture once, a cache line at a burst;
    the lines the next macroblock most likely wants are asked for while its words are read, four at a
    time; macroblocks where nothing moved or is coded are passed over by the smoothing at one look;
    a coefficient is one load, not three.
    The band pays only where it stays near: the program tells the shell which of its memory it is
    busiest in (the band, its state, the stack), and the kernel moves up to 48 KB of those pages onto
    the processor's own memory under it (`room_near`, 54 ns a line against 238); its code gains
    nothing there (in the model), so it stays. Built, not yet run.
    A picture is handed over once, not in 56 pieces each copied twice: the decoder turns its rows
    straight into a frame of its own, the shell gives the DMA channel that memory's bus addresses,
    and the next picture is made while the channel sends this one (some 3.3 ms, the 2700G's pace).
    The two frames (245 KB at 320 x 240) lie in a room beside the program's, opened with the film's
    first such picture and gone with the film; with no memory to spare it goes in pieces as before.
    A picture is shown only once it is there. In the model, the first 240 pictures of the test film,
    working memory on the chip: 6.8 ms a picture. *Not known:* any of it on the X51v;
  **The largest is 396 macroblocks (352 x 288).** Worked out, not measured on
  the X51v: 16 ms a picture at 320 x 240, so about 40 % of the CPU at 24 a
  second; 640 x 480 would take four times that, more than there is, and is
  refused with why. The line moves with the first run that times it (R1241).
  **Shown, on the PC only:** 74 generated films, all the tools the format
  has that Windows' encoder can be made to use, the same as Windows' own
  decoder to the bit; the same pixels through the player and its wall. *Not
  shown:* anything on the X51v, its speed above all.
  *Patents:* some on this format hadn't run out in December 2026. This is for
  the owner's own Axim; publishing it is a decision not made, so it is in
  commits of its own that can be left out.
- **B7. What the chip can't draw of Windows Media Video 7 and 8 the CPU
  does, B6's way** (2026-12-27; Claude's call, the owner's delegation
  2026-11-30). Windows' own encoder turns the format's smoothing on for
  every film of 320 x 240 or less, so these are the ordinary ones.
  **What others do.** FFmpeg smooths them by H.263's filter, which isn't the
  format's: 0.6 to 2.6 levels off Windows' picture on average, film by film. **Ours is
  Windows' own**, found by holding each step against its decoder:
  - *films with smoothing*: every picture in cached RAM lent from the end of
    the read-ahead ring, the edges between all 8 x 8 blocks smoothed (never
    those within one), a line at a time, half a macroblock behind the
    drawing. One rule for all, where the chip's road has two;
  - *"J" key pictures*, each block predicted one of twelve ways from the
    finished pixels beside it: in a film without smoothing they are made in a
    band of 24 lines and written once, and the chip goes on from them;
  - *Windows Media 7 under 320 x 240*: at 128 kbit/s or less its predicted
    pictures' intra blocks start from the mean of the pixels beside them.
    The rate is known only at the first picture, so all that small are the
    CPU's;
  - both formats' color steps are their brightness's: FFmpeg's table is one
    step off at every other step size, the whole of its color drift.
  **The largest smoothed film is 352 x 288**, B6's line and as little
  measured; larger ones without smoothing stay the chip's.
  **Shown, on the PC only**, against Windows' decoder over 11 generated films:
  every key picture of a smoothed film (91) the same to the bit, both kinds;
  whole films within 0.03 of a level on average (a pixel in a thousand is off by the
  half blocks' rounding, which isn't known); Windows Media 7 within 0.07; the
  chip's (its twin's) 0.16. *Not shown:* anything on the X51v.
  **Size:** 27.8 KB, 8 of them tables.
- **B8. H.263, Flash's H.263 and the WAV format's old sounds** (2026-12-27;
  Claude's call). Phones' `.3gp` films, old camera and Flash films, and old
  AVI files' sound. **What others do.** FFmpeg has a decoder with its own
  picture loop for each and tables of 64 K entries for the two telephone
  laws; the X51v's player has a DLL a sound. **Ours:**
  - *H.263* (its later form's own sizes and clock too) *and Flash's kind* are
    a second way to read a head and a coefficient in `lib/mpeg4`: the
    macroblocks, the chip's road, the turning and the wall are MPEG-4's own.
    Flash's pictures that nothing is built on are drawn from the newer of the
    two kept pictures and can be passed over as B pictures are;
  - H.263's optional annexes that change the picture (its own smoothing,
    advanced prediction, slices) are refused by name;
  - *G.711's two laws, Microsoft's ADPCM and GSM 6.10* are `rp_voice::old`,
    played by the Music player for films and WAV files alike.
  **Shown, on the PC only.** Against FFmpeg's decoder, 19 generated films
  (128 x 96 to 640 x 480, both heads, four vectors, resync points, passed
  pictures): every picture there, within 0.09 of a level on average. The
  sounds: every sample FFmpeg's. Damaged films end; random data draws every
  macroblock once. *Not shown:* anything on the X51v.
- **B9. Motion JPEG, and cameras' QuickTime files** (2026-12-27; Claude's
  call). Digital cameras' films before H.264, in `.avi` and `.mov`. A crate
  of its own, `lib/mjpeg`, from ITU-T T.81. **What others do.** FFmpeg and
  libjpeg run the transform on the CPU, then pass over every pixel again:
  JPEG's 0 to 255 brought to video's 16 to 235, and the color most cameras
  keep for every row to every second one. **Ours** does both to the
  coefficients, and the chip makes every pixel:
  - *the range* is multiplied into the step sizes: free;
  - *two color blocks become one* by a table worked out from the transform,
    eight products for each of the few coefficients color has;
  - where color is kept for every row, a row of blocks waits as coefficients
    (a few KB, at the ring's end), not as pixels.
  4:2:0, 4:2:2, 4:4:0, 4:4:4 and gray; two fields in a picture and
  progressive JPEG are refused by name.
  *QuickTime:* its second handler box hid the pictures' track, so no `.mov`
  by QuickTime's own writers opened; its plain samples (`sowt`, `twos`,
  `raw `, `ulaw`, `alaw`) play, many to a packet.
  **Shown, on the PC only.** Against FFmpeg's pixels brought to the same
  range, 9 generated films of every sampling to 640 x 480: every picture
  there, 0.27 of a level off in brightness and 0.38 in color on average, of which
  0.25 is rounding. Damaged films end; random data draws every macroblock
  once. *Not shown:* anything on the X51v; the size and rate it carries.
- **B11. Windows Media Audio Professional** (coding `0x162`; 2026-12-27;
  Claude's call): two channels, up to 48 kHz, in songs and in films, by
  `lib/wma/src/pro.rs`, from FFmpeg's decoder (LGPL, its notice kept), in a
  commit with B12 alone for its patents. FFmpeg works in floating point and
  expands each code book into lookups; **here** it is whole numbers, a code is
  found by its first eight bits (3.5 KB for seven books), and it all lies in
  the block the other decoders are lent. More channels, 96 kHz and frames of
  4,096 samples are refused in words. **Shown, on the PC only:** seven songs
  by Windows' own encoder, 48 to 440 kbit/s, 0.289 of a step off FFmpeg on
  average, which is the rounding to 16 bits. *Not shown:* its cost on the
  X51v.
- **B12. Windows Media Audio Lossless** (`0x163`; the same day and call):
  two channels, up to 48 kHz, 16 and 24 bits, by `lib/wma/src/lossless.rs`,
  its notice kept too. FFmpeg keeps three arrays a filter, 18 filters at
  their longest; **here** a sample and how it moves its weight share a word,
  and only the filters a song has take room. Windows' files don't say how
  long a frame is, so a packet's frames are read when the next packet has
  come; a seek goes on to the next packet marked as a start. **Shown, on the
  PC only:** every sample of three songs by Windows' encoder is the
  source's. *Not shown:* its cost on the X51v; the PC takes 1.3 times
  Professional's.
- **B10. Matroska, WebM and Flash files** (2026-12-27; Claude's call) are
  read by `lib/mkv` and `lib/flv` and joined by
  `services/video/src/clip/tagged.rs`. What they hold plays where the player
  has its decoder: MPEG-4, DivX 3, MPEG-1 and 2, Windows Media, H.263,
  Motion JPEG; MP3, AAC, AC-3, Layer II and the WAV format's kinds. H.264,
  VP6, VP8, VP9 and AV1 say their name. Vorbis goes to the Music player as
  the Ogg pages it knows, a page a packet, and FLAC as its own file. Opus
  and DTS beside a picture leave the film silent for now. A file that keeps
  each frame's first bytes only once (Matroska's header stripping): others
  copy the frame to put them back; **here** the frame is read to just behind
  them, in its place in the ring. **Shown, on the PC only:** 12 generated
  films, every picture there, within 0.04 of a level of FFmpeg's on average.
  *Not shown:* anything on the X51v. *Found with them:* a slice of an MPEG-4
  B picture may begin after macroblocks that have no bits, because the
  picture they lie in passed them over; ours took that for damage and copied
  the rest of the slice. Every such film was hit, AVI and MP4 too: ones by
  FFmpeg on several threads.
- **B5. Windows Media Video 7 and 8 and Microsoft's MPEG-4 (`WMV1`, `WMV2`,
  `MP42`, `MP43`; DivX 3 is the last by another name) are parsed by one
  crate, `lib/msmpeg4`, and drawn by the chip** (2026-12-27; Claude's call).
  The X51v's own player takes all four, so ours must. No description of them
  was ever published: they are read from FFmpeg's decoders, the crate under
  FFmpeg's license like `lib/wma`. **What others do.** FFmpeg expands the
  code books to 80 KB and makes every pixel on the CPU, Windows Media 8's
  half blocks and fine motion by code of their own. **Ours.** The four hand
  on MPEG-4's macroblocks, so the painter, the turning and the wall are the
  ones films already have:
  - the books are sorted lists entered by 7 bits: 22 KB;
  - *half blocks* (8 x 4 and 4 x 8), which the chip has no transform for,
    go to it as whole ones: a half block's wave is a sum of the 8 whole
    ones, so each coefficient is spread over 8 and the CPU makes no pixel;
  - *fine motion* is the chip's own bicubic filter. At halves it is the
    same but for how it rounds; at quarters Windows Media 8 takes the mean
    of a pixel and the half beside it, which the chip's quarter comes near.
  **Shown, on the PC only.** Against FFmpeg's decoder: generated films of
  all four within 0.06 of a level on average and 3 at most; the start of a
  film by Microsoft's own encoder, with half blocks and fine motion, 0.02
  after 64 pictures from one key picture, not growing. Random data ends and
  draws every macroblock once. *Not shown:* anything on the X51v.
  The three kinds of film the chip can't draw are B7's.
  **Size:** 42.5 KB in the film program (19 of code, 23 of tables), built
  small, as its codes are an estimated 1 % of the processor.
- **B11. A Windows Media film's sound is read apart from its pictures**
  (2026-12-27; Claude's call; amends A7's one ring for this container). Such
  a file is made to be sent steadily, so a second of sound may lie seconds
  after its pictures: 1.5 s in a 320 x 240 one. The decoder's own pictures
  take 255 KB of the ring, so what was left filled with pictures not due, the
  sound behind them could not be read, and the clock, which is the sound's,
  stood: on the X51v 4.7 s of silence in 10, the CPU at rest a third of it,
  no picture late. **What others do.** Windows Media Player and FFmpeg's
  players buffer more, five seconds and as many MB as it takes. **Ours:**
  - the sound has 48 KB of its own that no picture can fill, and a second
    walk through the file, taken only when the pictures' own walk does not
    bring it in time; a file that keeps both together is read once;
  - while the sound is short the film's thread sleeps after each picture, so
    the loop can read the card, a picture due or not;
  - pictures 1.5 s late with no key picture read ahead: the file is looked in
    for a later one and those between are never read. The sound is not
    touched;
  - the ring is 448 KB (384 before): the 48 and 16 more.
  **Shown, on the PC only:** a film with its sound 3 s behind its pictures
  stood for good after one picture as it was; now every picture and every
  sound comes, from the start and after a seek, with no break. The log names
  each break in a film's sound and each picture up too long. *Not shown:*
  anything on the X51v (R1252).
- **B13. A seek is heard after a second at the latest** (2026-12-28; Claude's
  call; R1255). A place is reached from the key picture before it, every
  picture between drawn first: 1.9 and 3.1 s on the X51v in kit 22.1's log,
  silent and still. **What others do.** They wait it out, or start at the key
  picture, seconds from the place asked for. **Ours:** within a second the
  very picture, as before; after one, the sound goes on from the very place
  and the pictures come up to it as late ones do (the next key picture read
  ahead, or a later one looked for in the file). Held up, or under a finger, a
  film still waits for the very picture. Its time stays at the place asked for
  meanwhile; it went back to the old picture's until the new one was up.
  **Shown, on the PC only:** a decoder of 300 ms a picture, six pictures from
  the key one: heard 1.2 s after, where the picture took 1.8. *Not shown:* the
  sound's start and the pictures after it on the X51v (R1255).
