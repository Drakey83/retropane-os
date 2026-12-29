# Videos: the app, its films and its full screen (R1111)

The look is the pick of 2026-12-25: page **B, Edge to edge**, and full
screen **1, one glass bar** ([film-page.jpg](mockups/film/film-page.jpg),
[film-full.jpg](mockups/film/film-full.jpg)). The band's three-dot menu is
on it by the rule for every full-screen app (2026-12-18), which the mock-up
left out. Everything else here is Claude's call. The engine is ADR-0042's.

## What others do, and what ours does better

| | Theirs | Ours |
|---|---|---|
| Finding films: Windows Media Player 10 Mobile | "Update library" by hand, one folder or all | Both cards walked by themselves, a folder at a time between the screen's frames, once a card |
| iPod, Android | A database a PC or a service makes; a renamed file is lost or listed twice | What is kept (picture, size, length, or why it can't play) is found by the file's own path and size, on the card, once ever, refusals too |
| A film that can't play: WMP Mobile | "The file format is not supported", after the tap | Known before the tap, on its row, in words |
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
6. **`shell/player/src/reel.rs`**: what the loop does with one engine and
   one decoder: the film asked for opened and shut with its place kept, the
   cards walked, the unknown films learned (below). No hardware either.
7. **`shell/today/src/image/film.rs`**: the X51v's part. One thread above
   the shell's loop (86; the pen's is 85, the loop's 90) draws ahead and posts each picture's three
   registers to the display (ADR-0042 rule 3); the loop reads the card.
   While a film is open the 2D renderer writes its own flips instead of
   posting them: the display takes one list at a time.

## One engine, two jobs

The decoder that plays a film also makes the list's small pictures, since
the 2700G has one and the memory holds one engine. So it takes turns, only
while Videos is in front and nothing plays: the film, held up, is shut
with its picture left on the panel in a frame the next film isn't given; a
film nothing is known of is opened, sought a tenth of the way in (the
first pictures are black, or a maker's name), its picture made small and
kept with its size and length; and the stands ready again when all are
known. A tap in between is answered first. What can't be played is kept as
that, so it is tried once ever; a card that couldn't be read is not kept.

The memory: six frames of 540 KB while a film may be needed (five will do),
the full screen's bar 720 KB once full screen is first asked for, all from
the graphics pool and back when the app is left. Short of it, Today's pages
lend their pictures, as they do to an app's lists; still short, the app
says.

## Minimized: heard, not seen

2026-12-25, as Music does (R865). Minimized is the title bar's minimize,
Home, or Back on the page; closed is its X, a swipe in the switcher, or
Stop in Classic's list.

- **What others do.** Windows Media Player on Windows Mobile went on with
  the film's sound behind other programs, its decoding with it. Android and
  iOS stop a film's pictures, but keep the player's decoder and its buffers
  or ask the app to rebuild both.
- **Ours.** The sound goes on in the same stream, so there is no gap when
  the app goes. The pictures' packets are passed over by their headers and
  not kept, none is decoded, and everything of the 2700G goes back: the
  plane, the frames (3.2 MB), the bar's 720 KB, the decoder's clock, and the
  posted flips Today's motion uses. The film's thread wakes five times a
  second only to see its end. Come back, frames are taken anew (sound still
  on) and the film is sought to the moment being heard: from the key picture
  before it, exact. That return is a seek, so the sound stops while the
  picture is drawn up to; each one's length is in the run log ("the picture
  at ... ms after it was asked for").
- **A film held up** has nothing to be heard: minimized, it is shut and its
  place kept.
- **Its end** goes by Settings > When a film ends: it stops, the next one
  plays, or it plays again.
- **A song or a station begun** shuts it, its place kept. **A game** does too,
  before anything is lent to the game: Game Mode's budget sees none of it.
- **What it costs** is in the run log at each change ("films: seen for",
  "films: heard alone for": the thread's and the loop's time).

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
  decoder is free, the newest place only. A picture not there after a second
  is not waited for: the sound goes on from the place, the pictures catch up
  (ADR-0042 B13).
- **Left:** minimized, a film that plays is heard on (above); closed, it
  stops and its place is kept, and opened again it starts there. Locked with
  the app in front, it is held up. A game stops it first and has its memory
  and its 2700G memory back.
- **Late pictures, damage, formats:** ADR-0042's.
- **Why a film can't play** is on its row, in words that say whose fault it
  is: "H.264 is too new for the Axim's chip" for the kinds the 2700G hasn't
  the steps for, "MPEG-2 films aren't played yet" for those it has. No word
  of LegacySync until it can play one (the decision 14, 2026-12-25).
- **No card, or only the other one:** the app opens and says there are no
  films; a CF card's are found and learned with the install's card out,
  known until the next start.
- **Not in the list:** RetroPane's own folders (`RPSYS`, `Ports`) and
  hidden ones.
- **A film opened in full screen** (the setting) opens turned at once.

## Build list

| Item | From | Status | Code | Id | Level | Proof |
|---|---|---|---|---|---|---|
| Page B, edge to edge, light and dark | 2026-12-25 | built | apps/videos/src/lib.rs, apps/videos/src/bar.rs | b1 | code | test xtask/src/conformance.rs:every_app_has_its_own_light_look |
| Full screen 1, one glass bar, the X51v held turned | 2026-12-25 | built | apps/videos/src/lib.rs, apps/videos/src/bar.rs | b2 | code | test apps/videos/src/tests.rs:the_film_itself_tapped_is_the_whole_screen |
| The other films of both cards, found by themselves, a picture and the length read once | sheet | built | shell/player/src/films.rs, apps/videos/src/films.rs | b3 | code | test shell/player/src/films_tests.rs::films_are_found_wherever_they_lie_on_both_cards |
| A film that can't play says why on its row | sheet | built | apps/videos/src/films.rs, shell/player/src/films.rs | b4 | code | test shell/player/src/reel_tests.rs::a_film_that_cannot_play_says_why_and_is_not_tried_again |
| D-pad and stylus reach everything, turned with the picture in full screen | 2026-12-03 | built | apps/videos/src/lib.rs, shell/core/src/whole.rs | b5 | code | test apps/videos/src/tests.rs:the_d_pad_reaches_everything_on_the_page |
| A film takes up where it was left | sheet | built | shell/player/src/films.rs | b6 | code | test shell/player/src/reel_tests.rs::a_film_is_left_where_it_was_and_goes_on_there |
| A drag moves the film to the newest place only | sheet | built | shell/player/src/film.rs | b7 | code | test apps/videos/src/tests.rs::a_drag_on_the_seek_bar_shows_its_time_at_once_and_asks_for_the_newest |
| The three-dot menu, Settings and About | 2026-12-18 | built | apps/videos/src/lib.rs | b8 | code | test apps/videos/src/tests.rs:the_menu_has_its_room_from_the_film_and_the_pages_all_of_it |

## WM parity

What Windows Media Player 10 Mobile offered for videos, a row each.

| Windows Mobile | Ours | Status | Code | Id | Level | Proof |
|---|---|---|---|---|---|---|
| Library: My Videos, by name | the list under the film, both cards, by itself | built | apps/videos/src/lib.rs, shell/player/src/films.rs | w1 | code | test apps/videos/src/tests.rs::it_opens_on_the_film_last_seen_and_lists_the_others_after_it |
| Update Library, by hand | the cards walked by themselves | built | shell/player/src/films.rs | w2 | code | test shell/player/src/films_tests.rs::films_are_found_wherever_they_lie_on_both_cards |
| Play, pause | the bar's middle key, the centre key | built | apps/videos/src/lib.rs | w3 | code | test apps/videos/src/tests.rs::the_keys_say_what_is_wanted |
| Stop | Back key to the start; the app's X stops it and keeps the place | built | apps/videos/src/lib.rs, shell/core/src/whole.rs | w4 | code | test apps/videos/src/tests.rs::back_leaves_the_full_screen_first_then_the_app |
| Plays on behind other programs | minimized, heard on with no picture decoded | built | shell/player/src/reel.rs, shell/player/src/film.rs | w5 | code | test shell/player/src/reel_tests.rs::minimized_a_film_plays_on_and_is_seen_again_where_it_is |
| Previous, next, their long press winding | previous, next; left and right on the seek bar step 10 s | built | apps/videos/src/lib.rs | w6 | code | test apps/videos/src/tests.rs::the_keys_say_what_is_wanted |
| Seek bar, elapsed and total time | the same, following the stylus | built | apps/videos/src/bar.rs | w7 | code | test apps/videos/src/tests.rs::a_drag_on_the_seek_bar_shows_its_time_at_once_and_asks_for_the_newest |
| Volume, mute | the speaker key: the seek bar is the level for 3 s, down to 0 | built | apps/videos/src/lib.rs | w8 | code | test apps/videos/src/tests.rs::the_sound_is_on_the_seek_bar_for_a_while |
| Full screen; Options > Video: play in full screen never or always | Full screen; Settings > Films open | built | apps/videos/src/lib.rs | w9 | code | test apps/videos/src/tests.rs::films_open_in_full_screen_when_set_to |
| Options > Video: fit to window, rotate | always fitted, its shape kept; full screen turned | built | shell/player/src/film.rs | w10 | code | test shell/player/src/film_tests.rs::a_film_is_as_large_as_its_room_and_keeps_its_shape |
| Repeat | Settings > When a film ends | built | apps/videos/src/lib.rs | w11 | code | test apps/videos/src/tests.rs::a_film_that_ends_is_followed_by_the_next_when_set_to |
| Properties: size, rate, length | on the film's row | built | apps/videos/src/lib.rs | w12 | code | no test |
| Files: WMV and ASF (also AVI and MPEG with others' decoders) | MPEG-4 in AVI and MP4; a WMV is listed with its reason. WMV itself comes after (ADR-0042 rule 1; R1114) | built | services/video/src/lib.rs | w13 | code | test shell/player/src/film_tests.rs::a_film_plays_to_its_end_in_time_with_its_sound |
| Menu: About | the three-dot menu's | built | apps/videos/src/lib.rs | w14 | code | test xtask/src/conformance.rs::every_full_screen_app_keeps_the_frame_s_rules |

## Checks

- **On the PC:** the app's, the shell's and the reel's tests; the real app's
  pages beside the picked mock-ups (`RP_PREVIEW_ONLY=film cargo xtask
  ui-preview`: `film-app*.png` against `film-b-edge*.png` and
  `film-full-1.png`).
- **In the emulator:** `cargo xtask emu-videos`: a card with a 24 s film, two
  of 2 s and a file that is no film; opened from Start, a film played from
  the list, the one before it by the bar's key, sought, held up, shown full,
  its bar in and out, Back to the page as it was, minimized with its sound going on, come back
  to where it is heard, and closed by its X. The decoder is
  its software twin, built in for this check only. The emulator neither
  enlarges a plane nor reads the chroma halves side by side, so sizes and
  every second row's color are wrong there and say nothing of the X51v
  (docs/hw/2700g.md has both, measured).
- **On the X51v:** `cargo xtask film-replay` makes the unattended walk;
  `RP_TODAY_FILM_WATCH=1` adds R1113's signatures.
