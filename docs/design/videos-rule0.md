# Videos: the app, its films and its full screen (R1111)

The look is the owner's pick of 2026-12-25 ("B and 1 for my non song
choices"): page **B, Edge to edge**, and full screen **1, one glass bar**
([film-page.jpg](mockups/film/film-page.jpg),
[film-full.jpg](mockups/film/film-full.jpg)). Everything else here is
Claude's call (the owner's delegation 2026-11-30). The engine is ADR-0042's.

## What others do, and what ours does better

| | Theirs | Ours |
|---|---|---|
| Finding films: Windows Media Player 10 Mobile | "Update library" by hand, one folder or all | Both cards walked by themselves, a folder at a time between the screen's frames, once a card |
| iPod, Android | A database a PC or a service makes; a renamed file is lost or listed twice | What is kept (picture, size, length, or why it can't play) is found by the file's own path and size, on the card, once ever, refusals too |
| A film that can't play: WMP Mobile | "The file format is not supported", after the tap | Known before the tap, on its row, in words: "H.264: convert it with LegacySync" |
| Its controls: YouTube, VLC, Apple | Drawn over the film by the CPU or GPU each frame; VLC's users complain of the half second they take | Drawn once into a second plane; the display blends it over the film itself, so the bar costs nothing a picture and is there the refresh after a tap |
| Full screen: WMP Mobile | Turned by the CPU, no controls until a key | Turned by the decoder, in the coefficients |
| A film's sound: most players | A second audio path, with its own volume and Bluetooth faults | The Music player's own road: the film is its "station", so the volume, the headphones, a headset and the equalizer are the ones that work already |
| A menu over a film: an overlay's usual fault | The film shows through or over the menu | The film's window is cut to what the menu leaves free |

## How it is built

1. **`apps/videos`** (`APVID`): the app's own program, like Music. It draws
   page B and the full-screen bar, and says what is wanted in words
   (`CARDFILM ...`); it never sees a path, a register or a film's bytes.
2. **`services/film`** (`FLMPR`): the film engine as a program behind the
   wall, held only while a film is open or looked at. It parses the file
   (untrusted bytes) and hands the shell the decoder's words. A crash in it
   closes the film, not the OS. It is let go before a game starts, and its
   memory with it.
3. **`services/video/src/call.rs`**: what crosses between them. In a call the program
   asks for file bytes and hands over batches of decoder words; the shell
   checks every one: a job's frames must be the film's own, a write only to
   the unit's two queues, a position inside the frame. So no film and no
   fault in the program can point the decoder, a bus master, anywhere else.
4. **`shell/player/src/film.rs`**: the film in the shell (state, clock,
   window, words), with no hardware in it, so the PC tests run it whole
   with the decoder's software twin.
5. **`shell/player/src/films.rs`**: the finder and what is kept
   (`RPSYS/FILMS.RPC`).
6. **`shell/today/src/image/film.rs`**: the X51v's part. One thread above
   the shell's loop (85) draws ahead and posts each picture's three
   registers to the display (ADR-0042 rule 3); the loop reads the card.
   While a film is open the 2D renderer writes its own flips instead of
   posting them: the display takes one list at a time.

## Rules

- **Planes** (ADR-0022, ADR-0023, ADR-0034). On page B the video plane lies
  over the screen in the film's window. In full screen the order turns: the
  film lowest, over a black background, and above it an ARGB4444 picture,
  clear but for the bar. The bar slides by its picture's start address, a
  refresh a step, and the CPU draws nothing. No 3D scene is open while a
  film shows (ADR-0034 amendment P rule 4); the graphics service refuses
  one, and refuses its own layer.
- **Full screen** is reached by the sign on the bar, a tap on the film, the
  right soft key or the centre key on the film. Any touch or key shows the
  bar first; it hides 3 s after the last one, never while held up or while
  a drag is on. Back (either soft key) leaves full screen, never the app.
- **D-pad** in full screen is turned with the picture. Left and right on
  the seek bar step 10 s; on the page they walk the keys.
- **Seeks:** a drag shows its time at once and moves the film when the
  decoder is free, the newest place only.
- **Left:** the app put away or closed, a film stops and its place is kept;
  opened again it starts there. A game stops it first and has its memory
  and its 2700G memory back.
- **Late pictures, damage, formats:** ADR-0042's.
- **Not in the list:** RetroPane's own folders (`RPSYS`, `Ports`) and
  hidden ones.
